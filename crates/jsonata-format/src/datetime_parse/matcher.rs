//! Direct memoized matcher for date/time pictures.

use crate::Error;
use crate::datetime::{DTSpec, MAX_MATCH_SIZE, day_name, fractional_seconds_format, month_name};
use crate::integer::{IntCase, IntPrimary, letters_to_decimal, parse_int_runes, roman_to_decimal};
use crate::runes::{canonicalize, index_rune};
use crate::words::{WordTable, words_to_number};

pub(super) const MP_NONE: u8 = 0;
const MP_INT_DECIMAL: u8 = 1;
const MP_INT_LETTERS: u8 = 2;
const MP_INT_ROMAN: u8 = 3;
const MP_INT_WORDS: u8 = 4;
const MP_TIMEZONE: u8 = 5;
const MP_FRACTION: u8 = 6;
const MP_NAMES: u8 = 7;

const MEMO_FAILED: u8 = 1;
const MEMO_VISITED: u8 = 2;

#[derive(Clone, Default)]
pub(super) struct MPart {
    is_literal: bool,
    literal: Vec<u32>,
    pub(super) component: u32,

    words: bool,
    chars: Vec<u32>,
    prefix: Vec<Vec<u32>>,
    has_separator: bool,
    separator: Vec<u32>,
    minutes: bool,
    has_width: bool,
    width: i64,
    ordinal: bool,
    pub(super) parse_kind: u8,

    upper: bool,
    zero_code: u32,
    group_chars: Vec<u32>,
    names: Vec<(Vec<u32>, i64)>,
}

fn append_char_range(dst: &mut Vec<u32>, lo: u32, hi: u32) {
    let mut r = lo;
    while r <= hi {
        dst.push(r);
        if r == u32::MAX {
            break;
        }
        r += 1;
    }
}

fn apply_int_format_matcher(mp: &mut MPart, f: &crate::integer::IntFormat) -> Result<(), Error> {
    match f.primary {
        IntPrimary::Letters => {
            append_char_range(&mut mp.chars, u32::from(b'A'), u32::from(b'Z'));
            mp.parse_kind = MP_INT_LETTERS;
            mp.upper = f.tcase == IntCase::Upper;
        }
        IntPrimary::Roman => {
            for b in b"MDCLXVI" {
                mp.chars.push(u32::from(*b));
            }
            mp.parse_kind = MP_INT_ROMAN;
            mp.upper = f.tcase == IntCase::Upper;
        }
        IntPrimary::Words => {
            mp.words = true;
            mp.parse_kind = MP_INT_WORDS;
        }
        IntPrimary::Decimal => {
            append_char_range(&mut mp.chars, u32::from(b'0'), u32::from(b'9'));
            if f.parse_width != 0 {
                mp.has_width = true;
                mp.width = f.parse_width;
            }
            mp.ordinal = f.ordinal;
            mp.parse_kind = MP_INT_DECIMAL;
            mp.zero_code = f.zero_code;
            if f.regular {
                mp.group_chars.push(f.group_char);
            } else {
                for g in &f.groups {
                    if !mp.group_chars.contains(&g.character) {
                        mp.group_chars.push(g.character);
                    }
                }
            }
        }
        IntPrimary::Sequence => {
            return Err(Error::with_value("D3130", f.token.clone()));
        }
    }
    Ok(())
}

pub(super) fn build_m_parts(spec: &DTSpec) -> Result<Vec<MPart>, Error> {
    let mut out = Vec::with_capacity(spec.parts.len());
    for part in &spec.parts {
        let mut mp = MPart::default();
        if part.is_literal {
            mp.is_literal = true;
            mp.literal = canonicalize(&part.literal);
            out.push(mp);
            continue;
        }
        mp.component = part.component;
        if part.component == u32::from(b'Z') || part.component == u32::from(b'z') {
            mp.parse_kind = MP_TIMEZONE;
            let mut parts: Vec<Vec<u32>> = Vec::new();
            if part.component == u32::from(b'z') {
                for s in ["G", "M", "T"] {
                    parts.push(s.bytes().map(u32::from).collect());
                }
                parts.push(vec![u32::from(b'-'), u32::from(b'+')]);
            } else {
                parts.push(vec![u32::from(b'-'), u32::from(b'+')]);
            }
            mp.prefix = parts;
            append_char_range(&mut mp.chars, u32::from(b'0'), u32::from(b'9'));
            if part.has_integer_format && part.int_fmt.regular {
                mp.has_separator = true;
                mp.separator = canonicalize(&[part.int_fmt.group_char]);
            } else if part.has_integer_format && part.int_fmt.mandatory_digits <= 2 {
                mp.minutes = true;
            }
            if part.has_integer_format && part.int_fmt.parse_width != 0 {
                if mp.has_separator {
                    mp.has_width = true;
                    mp.width = part.int_fmt.group_pos;
                } else if part.int_fmt.mandatory_digits == 2 || part.int_fmt.mandatory_digits == 4 {
                    mp.has_width = true;
                    mp.width = part.int_fmt.mandatory_digits;
                }
            }
        } else if part.component == u32::from(b'f') {
            mp.parse_kind = MP_FRACTION;
            append_char_range(&mut mp.chars, u32::from(b'0'), u32::from(b'9'));
            if part.has_integer_format
                && part.int_fmt.parse_width > 0
                && part.int_fmt.primary == IntPrimary::Decimal
            {
                let ff = fractional_seconds_format(part)?;
                if ff.min_digits == ff.max_digits {
                    mp.has_width = true;
                    mp.width = ff.min_digits;
                }
            }
        } else if part.has_integer_format {
            apply_int_format_matcher(&mut mp, &part.int_fmt)?;
        } else {
            append_char_range(&mut mp.chars, u32::from(b'A'), u32::from(b'Z'));
            mp.parse_kind = MP_NAMES;
            let use_width = part.has_width && part.width_has_max && part.width_max != 0;
            let cut_len = part.width_max;
            if part.component == u32::from(b'M') || part.component == u32::from(b'x') {
                for idx in 1..=12usize {
                    let name = month_name(idx as i64);
                    let key = name_key(name, use_width, cut_len);
                    mp.names.push((key, idx as i64));
                }
            } else if part.component == u32::from(b'F') {
                for idx in 1..=7usize {
                    let name = day_name(idx as i64);
                    let key = name_key(name, use_width, cut_len);
                    mp.names.push((key, idx as i64));
                }
            } else if part.component == u32::from(b'P') {
                mp.names
                    .push((b"AM".iter().map(|&b| u32::from(b)).collect(), 0));
                mp.names
                    .push((b"PM".iter().map(|&b| u32::from(b)).collect(), 1));
            } else {
                let val = if part.has_component {
                    vec![part.component]
                } else {
                    Vec::new()
                };
                return Err(Error::with_value("D3133", val));
            }
        }
        out.push(mp);
    }
    Ok(out)
}

fn name_key(name: &str, use_width: bool, cut_len: i64) -> Vec<u32> {
    let mut rs: Vec<u32> = name.bytes().map(u32::from).collect();
    if use_width {
        let cap = cut_len.max(0) as usize;
        if cap < rs.len() {
            rs.truncate(cap);
        }
    }
    canonicalize(&rs)
}

// ---- matchParts cursor ----

#[derive(Clone, Default)]
struct CursorState {
    low: i64,
    high: i64,
    key: i64,
    first: i64,
    has_run_ends: bool,
    run_ends: Vec<i64>,
    depth: usize,
    positions: Vec<i64>,
    opt_kind: Vec<i32>,
    opt_sep: Vec<u32>,
    tried: Vec<usize>,
}

fn cursor_run_end(mp: &MPart, cs: &mut CursorState, text: &[u32], pos: i64) -> i64 {
    if !cs.has_run_ends {
        let length = text.len();
        cs.run_ends.clear();
        cs.run_ends.resize(length + 1, 0);
        if let Some(slot) = cs.run_ends.get_mut(length) {
            *slot = length as i64;
        }
        for i in (0..length).rev() {
            let in_chars = text.get(i).is_some_and(|r| mp.chars.contains(r));
            let next_val = cs.run_ends.get(i + 1).copied().unwrap_or(length as i64);
            if let Some(slot) = cs.run_ends.get_mut(i) {
                *slot = if in_chars { next_val } else { i as i64 };
            }
        }
        cs.has_run_ends = true;
    }
    let pos = pos.max(0);
    if pos as usize >= cs.run_ends.len() {
        return text.len() as i64;
    }
    cs.run_ends.get(pos as usize).copied().unwrap_or(0)
}

fn starts_with_runes(text: &[u32], pos: i64, word: &[u32]) -> bool {
    if pos < 0 {
        return false;
    }
    let start = pos as usize;
    let Some(end) = start.checked_add(word.len()) else {
        return false;
    };
    if end > text.len() {
        return false;
    }
    text.get(start..end) == Some(word)
}

fn word_list_len(wt: &WordTable, list_id: i32) -> usize {
    if list_id < 0 {
        return 1;
    }
    wt.lists.get(list_id as usize).map_or(0, |l| l.words.len())
}

fn ensure_cursor_arrays(cs: &mut CursorState, depth: usize) {
    while cs.positions.len() <= depth {
        cs.positions.push(0);
        cs.opt_kind.push(0);
        cs.opt_sep.push(0);
        cs.tried.push(0);
    }
}

fn push_word_cursor(mp: &MPart, cs: &mut CursorState, wt: &WordTable, text: &[u32], pos: usize) {
    let d = cs.depth;
    ensure_cursor_arrays(cs, d);
    if let Some(slot) = cs.positions.get_mut(d) {
        *slot = pos as i64;
    }
    if let Some(slot) = cs.tried.get_mut(d) {
        *slot = 0;
    }
    let (kind, sep) = if pos < text.len() {
        let ch = text.get(pos).copied().unwrap_or(0);
        if let Some(li) = wt.list_for(ch) {
            (li as i32, 0)
        } else if ch == u32::from(b'-') || ch == u32::from(b',') || ch == u32::from(b' ') {
            (-1, ch)
        } else {
            (-2, 0)
        }
    } else {
        (-2, 0)
    };
    if let Some(slot) = cs.opt_kind.get_mut(d) {
        *slot = kind;
    }
    if let Some(slot) = cs.opt_sep.get_mut(d) {
        *slot = sep;
    }
    let _ = mp;
    cs.depth = d + 1;
}

#[allow(clippy::too_many_arguments)]
fn start_cursor(
    mp: &MPart,
    cs: &mut CursorState,
    wt: &WordTable,
    text: &[u32],
    pos: i64,
    base: i64,
    _stride: i64,
    memo: &mut [u8],
    lowest_tried: &mut [i64],
) {
    if mp.words {
        cs.depth = 0;
        let idx = base + pos;
        let visited = memo.get(idx as usize).copied().unwrap_or(0) & MEMO_VISITED != 0;
        if !visited {
            push_word_cursor(mp, cs, wt, text, pos.max(0) as usize);
        }
        return;
    }
    cs.low = 0;
    cs.high = -1;
    cs.key = -1;
    cs.first = -1;
    let length = text.len() as i64;
    if mp.is_literal {
        if starts_with_runes(text, pos, &mp.literal) {
            let end = pos + mp.literal.len() as i64;
            cs.low = end;
            cs.high = end;
        }
        return;
    }
    let mut from = pos;
    for pref in &mp.prefix {
        if from >= length {
            return;
        }
        let ch = text.get(from as usize).copied().unwrap_or(0);
        if !pref.contains(&ch) {
            return;
        }
        from += 1;
    }
    if mp.has_separator {
        let head = cursor_run_end(mp, cs, text, from);
        if head == from || !starts_with_runes(text, head, &mp.separator) {
            return;
        }
        from = head + mp.separator.len() as i64;
    }
    let mut end = cursor_run_end(mp, cs, text, from);
    if end == from {
        return;
    }
    if mp.has_width && mp.width != 0 {
        if !(mp.width > 0) || from.saturating_add(mp.width) > end {
            return;
        }
        end = from + mp.width;
    }
    if mp.minutes
        && end < length
        && text.get(end as usize) == Some(&u32::from(b':'))
        && cursor_run_end(mp, cs, text, end + 1) >= end + 3
    {
        cs.first = end + 3;
    }
    if (!mp.has_width || mp.width == 0) && !mp.ordinal {
        cs.key = base + end;
        cs.low = from + 1;
        let lt = lowest_tried.get(cs.key as usize).copied().unwrap_or(0);
        if lt == 0 {
            cs.high = end;
        } else {
            cs.high = (lt - 2).min(end);
        }
        return;
    }
    if !mp.ordinal {
        cs.low = end;
        cs.high = end;
    } else if end + 2 <= length {
        let s0 = text.get(end as usize).copied().unwrap_or(0);
        let s1 = text.get(end as usize + 1).copied().unwrap_or(0);
        let ok = (s0 == u32::from(b'T') && s1 == u32::from(b'H'))
            || (s0 == u32::from(b'S') && s1 == u32::from(b'T'))
            || (s0 == u32::from(b'N') && s1 == u32::from(b'D'))
            || (s0 == u32::from(b'R') && s1 == u32::from(b'D'));
        if ok {
            cs.low = end + 2;
            cs.high = end + 2;
        }
    }
}

fn next_cursor(
    mp: &MPart,
    cs: &mut CursorState,
    wt: &WordTable,
    text: &[u32],
    base: i64,
    memo: &mut [u8],
    lowest_tried: &mut [i64],
) -> i64 {
    if mp.words {
        let length = text.len() as i64;
        while cs.depth > 0 {
            let top = cs.depth - 1;
            let list_id = cs.opt_kind.get(top).copied().unwrap_or(-2);
            let count = if list_id >= 0 {
                word_list_len(wt, list_id)
            } else if list_id == -1 {
                1
            } else {
                0
            };
            let tried = cs.tried.get(top).copied().unwrap_or(0);
            if tried < count {
                let match_start = cs.positions.get(top).copied().unwrap_or(0);
                if list_id >= 0 {
                    let word = wt
                        .lists
                        .get(list_id as usize)
                        .and_then(|l| l.words.get(tried));
                    if let Some(slot) = cs.tried.get_mut(top) {
                        *slot = tried + 1;
                    }
                    if let Some(word) = word {
                        let pos = match_start + word.len() as i64;
                        let idx = base + pos;
                        let visited =
                            memo.get(idx as usize).copied().unwrap_or(0) & MEMO_VISITED != 0;
                        if pos <= length && starts_with_runes(text, match_start, word) && !visited {
                            if let Some(slot) = memo.get_mut(idx as usize) {
                                *slot |= MEMO_VISITED;
                            }
                            push_word_cursor(mp, cs, wt, text, pos as usize);
                        }
                    }
                } else {
                    let sep = cs.opt_sep.get(top).copied().unwrap_or(0);
                    if let Some(slot) = cs.tried.get_mut(top) {
                        *slot = tried + 1;
                    }
                    let pos = match_start + 1;
                    let idx = base + pos;
                    let visited = memo.get(idx as usize).copied().unwrap_or(0) & MEMO_VISITED != 0;
                    if pos <= length
                        && match_start < length
                        && text.get(match_start as usize) == Some(&sep)
                        && !visited
                    {
                        if let Some(slot) = memo.get_mut(idx as usize) {
                            *slot |= MEMO_VISITED;
                        }
                        push_word_cursor(mp, cs, wt, text, pos as usize);
                    }
                }
            } else {
                cs.depth -= 1;
                if top > 0 {
                    return cs.positions.get(top).copied().unwrap_or(-1);
                }
            }
        }
        return -1;
    }
    if cs.first != -1 {
        let end = cs.first;
        cs.first = -1;
        return end;
    }
    if cs.high < cs.low {
        return -1;
    }
    if cs.key != -1
        && let Some(slot) = lowest_tried.get_mut(cs.key as usize)
    {
        *slot = cs.high + 1;
    }
    let ret = cs.high;
    cs.high -= 1;
    ret
}

#[derive(Clone, Copy)]
pub(super) struct MatchSpan {
    pub(super) start: usize,
    pub(super) end: usize,
}

pub(super) fn match_parts(
    mparts: &[MPart],
    wt: &WordTable,
    timestamp: &[u32],
) -> Option<Vec<MatchSpan>> {
    let count = mparts.len();
    if count == 0 {
        return if timestamp.is_empty() {
            Some(Vec::new())
        } else {
            None
        };
    }
    let text = canonicalize(timestamp);
    let length = text.len();
    let stride = length + 1;
    let total = stride.checked_mul(count)?;
    if total == 0 || total > MAX_MATCH_SIZE as usize {
        return None;
    }
    let mut memo = vec![0u8; total];
    let mut lowest_tried = vec![0i64; total];
    let mut cursors = vec![CursorState::default(); count];
    let mut starts = vec![0i64; count];
    let mut ends = vec![0i64; count];
    starts[0] = 0;
    if let Some(cur) = cursors.first_mut() {
        start_cursor(
            mparts.first()?,
            cur,
            wt,
            &text,
            0,
            0,
            stride as i64,
            &mut memo,
            &mut lowest_tried,
        );
    }
    let mut depth = 1usize;
    while depth > 0 {
        let index = depth - 1;
        let base = (index * stride) as i64;
        let end = {
            let cur = cursors.get_mut(index)?;
            next_cursor(
                mparts.get(index)?,
                cur,
                wt,
                &text,
                base,
                &mut memo,
                &mut lowest_tried,
            )
        };
        if end == -1 {
            let idx =
                (index * stride).checked_add(starts.get(index).copied().unwrap_or(0) as usize)?;
            if let Some(slot) = memo.get_mut(idx) {
                *slot |= MEMO_FAILED;
            }
            depth -= 1;
        } else if index == count - 1 {
            if end == length as i64 {
                if let Some(slot) = ends.get_mut(index) {
                    *slot = end;
                }
                let mut spans = Vec::with_capacity(count);
                for i in 0..count {
                    spans.push(MatchSpan {
                        start: starts.get(i).copied().unwrap_or(0) as usize,
                        end: ends.get(i).copied().unwrap_or(0) as usize,
                    });
                }
                return Some(spans);
            }
        } else {
            let next_start = end.max(0) as usize;
            let next_idx = (index + 1) * stride + next_start;
            if memo.get(next_idx).copied().unwrap_or(0) & MEMO_FAILED == 0 {
                if let Some(slot) = ends.get_mut(index) {
                    *slot = end;
                }
                if let Some(slot) = starts.get_mut(index + 1) {
                    *slot = end;
                }
                if let Some(cur) = cursors.get_mut(index + 1) {
                    start_cursor(
                        mparts.get(index + 1)?,
                        cur,
                        wt,
                        &text,
                        end,
                        ((index + 1) * stride) as i64,
                        stride as i64,
                        &mut memo,
                        &mut lowest_tried,
                    );
                }
                depth += 1;
            }
        }
    }
    None
}

// ---- Component parsing ----

pub(super) fn parse_part_value(mp: &MPart, value: &[u32]) -> (i64, u8) {
    match mp.parse_kind {
        MP_INT_DECIMAL => {
            let digits: &[u32] = if mp.ordinal {
                if value.len() >= 2 {
                    value.get(..value.len() - 2).unwrap_or(&[])
                } else {
                    &[]
                }
            } else {
                value
            };
            let mut removed: Vec<u32> = Vec::with_capacity(digits.len());
            for &r in digits {
                if !mp.group_chars.contains(&r) {
                    removed.push(r);
                }
            }
            let ascii = if mp.zero_code != u32::from(b'0') {
                removed
                    .iter()
                    .map(|&r| {
                        if r >= mp.zero_code && r <= mp.zero_code.saturating_add(9) {
                            u32::from(b'0').wrapping_add(r - mp.zero_code)
                        } else {
                            r
                        }
                    })
                    .collect()
            } else {
                removed
            };
            match parse_int_runes(&ascii) {
                Some(v) => (v, 1),
                None => (0, 0),
            }
        }
        MP_INT_LETTERS => {
            let a_char = if mp.upper {
                u32::from(b'A')
            } else {
                u32::from(b'a')
            };
            let d = letters_to_decimal(value, a_char);
            if d.is_nan() { (0, 2) } else { (d as i64, 1) }
        }
        MP_INT_ROMAN => {
            let d = roman_to_decimal(value, !mp.upper);
            if d.is_nan() { (0, 2) } else { (d as i64, 1) }
        }
        MP_INT_WORDS => {
            let d = words_to_number(value);
            if d.is_nan() { (0, 2) } else { (d as i64, 1) }
        }
        MP_TIMEZONE => {
            let mut v: &[u32] = value;
            if mp.component == u32::from(b'z') && v.len() >= 3 {
                v = v.get(3..).unwrap_or(&[]);
            }
            let mut sign = 1i64;
            if v.first() == Some(&u32::from(b'-')) {
                sign = -1;
            }
            if !v.is_empty() {
                v = v.get(1..).unwrap_or(&[]);
            }
            let offset_hours;
            let mut offset_minutes = 0i64;
            if mp.has_separator && !mp.separator.is_empty() {
                let canon_v = canonicalize(v);
                let sep_canon = canonicalize(&mp.separator);
                let position = sep_canon.first().and_then(|&r| index_rune(&canon_v, r));
                match position {
                    None => {
                        offset_hours = parse_int_runes(v).unwrap_or(0);
                    }
                    Some(pos) => {
                        let pos = pos.min(v.len());
                        offset_hours = parse_int_runes(v.get(..pos).unwrap_or(&[])).unwrap_or(0);
                        let after = pos.saturating_add(mp.separator.len()).min(v.len());
                        offset_minutes =
                            parse_int_runes(v.get(after..).unwrap_or(&[])).unwrap_or(0);
                    }
                }
            } else if let Some(colon) = index_rune(v, u32::from(b':')) {
                offset_hours = parse_int_runes(v.get(..colon).unwrap_or(&[])).unwrap_or(0);
                offset_minutes = parse_int_runes(v.get(colon + 1..).unwrap_or(&[])).unwrap_or(0);
            } else {
                let numdigits = v.len();
                if numdigits <= 2 {
                    offset_hours = parse_int_runes(v).unwrap_or(0);
                } else {
                    offset_hours =
                        parse_int_runes(v.get(..numdigits - 2).unwrap_or(&[])).unwrap_or(0);
                    offset_minutes =
                        parse_int_runes(v.get(numdigits - 2..).unwrap_or(&[])).unwrap_or(0);
                }
            }
            let total = offset_hours
                .saturating_mul(60)
                .saturating_add(offset_minutes);
            (sign.saturating_mul(total), 1)
        }
        MP_FRACTION => {
            let n = value.len().min(3);
            let mut v: i64 = 0;
            for i in 0..n {
                if let Some(&c) = value.get(i)
                    && (u32::from(b'0')..=u32::from(b'9')).contains(&c)
                {
                    v = v
                        .saturating_mul(10)
                        .saturating_add(i64::from(c - u32::from(b'0')));
                }
            }
            for _ in n..3 {
                v = v.saturating_mul(10);
            }
            (v, 1)
        }
        MP_NAMES => {
            let key = canonicalize(value);
            for (k, v) in &mp.names {
                if *k == key {
                    return (*v, 1);
                }
            }
            (0, 0)
        }
        _ => (0, 0),
    }
}
