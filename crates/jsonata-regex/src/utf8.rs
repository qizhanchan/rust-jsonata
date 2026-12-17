//! WTF-8 decoding and JavaScript character predicates.
//!
//! Text and patterns are byte slices that may contain WTF-8 encoded lone
//! surrogates or invalid bytes. Code points are represented as `u32` because
//! lone surrogates are not valid Rust `char` values.

/// Replacement character returned for invalid byte sequences.
pub const REPLACEMENT: u32 = 0xFFFD;

/// Decodes one code point at `pos`, returning it and the bytes consumed.
///
/// Invalid bytes decode as U+FFFD and consume one byte. At the end of the
/// slice the size is zero.
pub fn decode(bytes: &[u8], pos: usize) -> (u32, usize) {
    let Some(&c) = bytes.get(pos) else {
        return (REPLACEMENT, 0);
    };
    if c < 0x80 {
        return (u32::from(c), 1);
    }
    let b1 = match bytes.get(pos + 1) {
        Some(&b) => b,
        None => return (REPLACEMENT, 1),
    };
    // Three-byte WTF-8 encoded lone surrogate.
    if c == 0xED && (0xA0..=0xBF).contains(&b1) {
        if let Some(&b2) = bytes.get(pos + 2)
            && b2 & 0xC0 == 0x80
        {
            let r =
                (u32::from(c) & 0x0F) << 12 | (u32::from(b1) & 0x3F) << 6 | (u32::from(b2) & 0x3F);
            return (r, 3);
        }
        return (REPLACEMENT, 1);
    }
    if (0xC2..=0xDF).contains(&c) && b1 & 0xC0 == 0x80 {
        let r = (u32::from(c) & 0x1F) << 6 | (u32::from(b1) & 0x3F);
        return (r, 2);
    }
    if (0xE0..=0xEF).contains(&c) && b1 & 0xC0 == 0x80 {
        if let Some(&b2) = bytes.get(pos + 2)
            && b2 & 0xC0 == 0x80
        {
            let r =
                (u32::from(c) & 0x0F) << 12 | (u32::from(b1) & 0x3F) << 6 | (u32::from(b2) & 0x3F);
            if (0xD800..=0xDFFF).contains(&r) {
                return (REPLACEMENT, 1);
            }
            return (r, 3);
        }
        return (REPLACEMENT, 1);
    }
    if (0xF0..=0xF4).contains(&c)
        && b1 & 0xC0 == 0x80
        && let Some(&b2) = bytes.get(pos + 2)
        && b2 & 0xC0 == 0x80
        && let Some(&b3) = bytes.get(pos + 3)
        && b3 & 0xC0 == 0x80
    {
        let r = (u32::from(c) & 0x07) << 18
            | (u32::from(b1) & 0x3F) << 12
            | (u32::from(b2) & 0x3F) << 6
            | (u32::from(b3) & 0x3F);
        if (0x10000..=0x10FFFF).contains(&r) {
            return (r, 4);
        }
    }
    (REPLACEMENT, 1)
}

/// Decodes the code point immediately before `pos` and returns it and its
/// byte length.
pub fn decode_back(bytes: &[u8], pos: usize) -> (u32, usize) {
    if pos == 0 {
        return (REPLACEMENT, 0);
    }
    let mut start = pos - 1;
    let mut n = 0usize;
    while start > 0 && bytes[start] & 0xC0 == 0x80 && n < 3 {
        start -= 1;
        n += 1;
    }
    let (r, size) = decode(bytes, start);
    if size == 0 || start + size != pos {
        return (REPLACEMENT, 1);
    }
    (r, size)
}

/// Encodes a code point as WTF-8 into `out`.
pub fn push_wtf8(out: &mut Vec<u8>, r: u32) {
    let u = if r > 0x10FFFF { REPLACEMENT } else { r };
    if u < 0x80 {
        out.push(u as u8);
    } else if u < 0x800 {
        out.push(0xC0 | ((u >> 6) as u8));
        out.push(0x80 | ((u & 0x3F) as u8));
    } else if u < 0x10000 {
        out.push(0xE0 | ((u >> 12) as u8));
        out.push(0x80 | (((u >> 6) & 0x3F) as u8));
        out.push(0x80 | ((u & 0x3F) as u8));
    } else {
        out.push(0xF0 | ((u >> 18) as u8));
        out.push(0x80 | (((u >> 12) & 0x3F) as u8));
        out.push(0x80 | (((u >> 6) & 0x3F) as u8));
        out.push(0x80 | ((u & 0x3F) as u8));
    }
}

/// Returns `pos` if it is already on a code point boundary, or the next
/// boundary after it if it lies inside a multi-byte WTF-8 sequence.
///
/// Invalid bytes are treated as one-byte U+FFFD characters, so a stray
/// continuation byte is itself a boundary.
pub fn ceil_char_boundary(bytes: &[u8], pos: usize) -> usize {
    if pos == 0 || pos >= bytes.len() {
        return pos;
    }
    let Some(&b) = bytes.get(pos) else {
        return pos;
    };
    if b < 0x80 || b & 0xC0 != 0x80 {
        return pos;
    }
    for back in 1..=3usize {
        let Some(start) = pos.checked_sub(back) else {
            break;
        };
        let (_, size) = decode(bytes, start);
        if size > back {
            let end = start.saturating_add(size);
            if end > pos && end <= bytes.len() {
                return end;
            }
        }
    }
    pos
}

/// First byte of the WTF-8 encoding of a code point.
pub fn first_byte(r: u32) -> u8 {
    if r < 0x80 {
        r as u8
    } else if r < 0x800 {
        0xC0 | (r >> 6) as u8
    } else if r < 0x10000 {
        0xE0 | (r >> 12) as u8
    } else if r <= 0x10FFFF {
        0xF0 | (r >> 18) as u8
    } else {
        0xEF
    }
}

fn single_char(iter: impl Iterator<Item = char>) -> Option<u32> {
    let mut it = iter;
    let first = it.next()?;
    if it.next().is_some() {
        return None;
    }
    Some(first as u32)
}

pub(crate) fn simple_lower(r: u32) -> Option<u32> {
    let c = char::from_u32(r)?;
    single_char(c.to_lowercase())
}

pub(crate) fn simple_upper(r: u32) -> Option<u32> {
    // U+0131 (dotless i) has a simple uppercase mapping to I in UnicodeData
    // but is Turkic-only for folding; ECMAScript does not fold it with i.
    if r == 0x0131 {
        return Some(r);
    }
    let c = char::from_u32(r)?;
    single_char(c.to_uppercase())
}

/// Code points whose simple uppercase/lowercase mappings form an asymmetric
/// orbit (one-way mappings that std does not resolve in both directions).
/// Each slice is sorted so its first element is the canonical minimum.
pub(crate) fn fold_family(r: u32) -> Option<&'static [u32]> {
    match r {
        0x0345 | 0x0399 | 0x03B9 | 0x1FBE => Some(&[0x0345, 0x0399, 0x03B9, 0x1FBE]),
        0x00B5 | 0x039C | 0x03BC => Some(&[0x00B5, 0x039C, 0x03BC]),
        0x1C88 | 0xA64A | 0xA64B => Some(&[0x1C88, 0xA64A, 0xA64B]),
        _ => None,
    }
}

/// JavaScript canonicalization for case-insensitive comparison.
pub fn canon_case(r: u32, unicode_mode: bool) -> u32 {
    // ASCII is identical in both modes and by far the common case.
    if r < 128 {
        if (b'a' as u32..=b'z' as u32).contains(&r) {
            return r - 32;
        }
        return r;
    }
    if !unicode_mode {
        if r == 0x0130 || r == 0x0131 {
            return r;
        }
        if let Some(u) = simple_upper(r)
            && u >= 128
        {
            return u;
        }
        return r;
    }
    if let Some(family) = fold_family(r) {
        return family.first().copied().unwrap_or(r);
    }
    // Unicode mode uses the minimum code point of the simple case-folding
    // orbit. The orbit of any one code point is tiny, so a fixed stack avoids
    // allocation on this hot path.
    let mut stack = [0u32; 16];
    let mut stack_len = 1usize;
    stack[0] = r;
    let mut seen = [0u32; 16];
    let mut seen_len = 0usize;
    let mut min = r;
    while stack_len > 0 {
        stack_len -= 1;
        let c = stack[stack_len];
        if seen[..seen_len].contains(&c) {
            continue;
        }
        if seen_len < seen.len() {
            seen[seen_len] = c;
            seen_len += 1;
        }
        if c < min {
            min = c;
        }
        for next in [simple_lower(c), simple_upper(c)].into_iter().flatten() {
            if next != c && !seen[..seen_len].contains(&next) && stack_len < stack.len() {
                stack[stack_len] = next;
                stack_len += 1;
            }
        }
    }
    min
}

/// Whether two code points are equal under JavaScript case folding.
pub fn fold_eq(a: u32, b: u32, unicode_mode: bool) -> bool {
    a == b || canon_case(a, unicode_mode) == canon_case(b, unicode_mode)
}

/// Whether `r` lies in `lo..=hi`, optionally case-insensitively.
pub fn rune_in_range_fold(r: u32, lo: u32, hi: u32, icase: bool, unicode_mode: bool) -> bool {
    if r >= lo && r <= hi {
        return true;
    }
    if !icase {
        return false;
    }
    let cr = canon_case(r, unicode_mode);
    let cl = canon_case(lo, unicode_mode);
    let ch = canon_case(hi, unicode_mode);
    if cl <= ch {
        cr >= cl && cr <= ch
    } else {
        cr >= ch && cr <= cl
    }
}

/// ECMAScript `\s` set.
pub fn is_space(r: u32) -> bool {
    matches!(
        r,
        0x09 | 0x0A
            | 0x0B
            | 0x0C
            | 0x0D
            | 0x20
            | 0xA0
            | 0x1680
            | 0x2028
            | 0x2029
            | 0x202F
            | 0x205F
            | 0x3000
            | 0xFEFF
    ) || (0x2000..=0x200A).contains(&r)
}

/// ASCII word character.
pub fn is_ascii_word(r: u32) -> bool {
    (b'A' as u32..=b'Z' as u32).contains(&r)
        || (b'a' as u32..=b'z' as u32).contains(&r)
        || (b'0' as u32..=b'9' as u32).contains(&r)
        || r == u32::from(b'_')
}

/// ECMAScript `\w` (with the optional case-folding quirk).
pub fn is_word_rune(r: u32, icase: bool, unicode_mode: bool) -> bool {
    if is_ascii_word(r) {
        return true;
    }
    icase && is_ascii_word(canon_case(r, unicode_mode))
}

/// Line terminator set used by `^`, `$` with `m`.
pub fn is_line_term(r: u32) -> bool {
    matches!(r, 0x0A | 0x0D | 0x2028 | 0x2029)
}

/// Whether `.` matches this code point.
pub fn dot_matches(r: u32, dotall: bool) -> bool {
    dotall || !matches!(r, 0x0A | 0x0D | 0x2028 | 0x2029)
}
