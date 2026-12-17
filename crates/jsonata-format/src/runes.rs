//! WTF-8 byte strings and code-point sequences.
//!
//! Public inputs can contain lone surrogates (stored as WTF-8), so the
//! formatting algorithms work on `u32` code points instead of Rust `char` or
//! `&str`.

/// Decodes one code point from WTF-8 bytes. Invalid sequences decode as
/// U+FFFD and consume one byte, matching the reference decoder.
pub(crate) fn decode_wtf8(bytes: &[u8], i: usize) -> (u32, usize) {
    let Some(&c) = bytes.get(i) else {
        return (0xFFFD, 0);
    };
    if c < 0x80 {
        return (u32::from(c), 1);
    }
    if c == 0xED
        && i + 2 < bytes.len()
        && (0xA0..=0xBF).contains(&bytes[i + 1])
        && bytes[i + 2] & 0xC0 == 0x80
    {
        let r = (u32::from(c & 0x0F) << 12)
            | (u32::from(bytes[i + 1] & 0x3F) << 6)
            | u32::from(bytes[i + 2] & 0x3F);
        return (r, 3);
    }
    if (0xC2..=0xDF).contains(&c) && i + 1 < bytes.len() && bytes[i + 1] & 0xC0 == 0x80 {
        let r = (u32::from(c & 0x1F) << 6) | u32::from(bytes[i + 1] & 0x3F);
        return (r, 2);
    }
    if (0xE0..=0xEF).contains(&c)
        && i + 2 < bytes.len()
        && bytes[i + 1] & 0xC0 == 0x80
        && bytes[i + 2] & 0xC0 == 0x80
    {
        let r = (u32::from(c & 0x0F) << 12)
            | (u32::from(bytes[i + 1] & 0x3F) << 6)
            | u32::from(bytes[i + 2] & 0x3F);
        if (0xD800..=0xDFFF).contains(&r) {
            return (0xFFFD, 1);
        }
        return (r, 3);
    }
    if (0xF0..=0xF4).contains(&c)
        && i + 3 < bytes.len()
        && bytes[i + 1] & 0xC0 == 0x80
        && bytes[i + 2] & 0xC0 == 0x80
        && bytes[i + 3] & 0xC0 == 0x80
    {
        let r = (u32::from(c & 0x07) << 18)
            | (u32::from(bytes[i + 1] & 0x3F) << 12)
            | (u32::from(bytes[i + 2] & 0x3F) << 6)
            | u32::from(bytes[i + 3] & 0x3F);
        if (0x10000..=0x10FFFF).contains(&r) {
            return (r, 4);
        }
    }
    (0xFFFD, 1)
}

/// Decodes all code points of a WTF-8 byte string.
pub(crate) fn bytes_to_runes(bytes: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let (r, size) = decode_wtf8(bytes, i);
        let size = if size == 0 { 1 } else { size };
        out.push(r);
        i += size;
    }
    out
}

/// Appends one code point in WTF-8 form.
pub(crate) fn append_rune(out: &mut Vec<u8>, r: u32) {
    if r < 0x80 {
        out.push(r as u8);
    } else if r < 0x800 {
        out.push(0xC0 | (r >> 6) as u8);
        out.push(0x80 | (r & 0x3F) as u8);
    } else if r < 0x10000 {
        out.push(0xE0 | (r >> 12) as u8);
        out.push(0x80 | ((r >> 6) & 0x3F) as u8);
        out.push(0x80 | (r & 0x3F) as u8);
    } else {
        out.push(0xF0 | ((r >> 18) & 0x07) as u8);
        out.push(0x80 | ((r >> 12) & 0x3F) as u8);
        out.push(0x80 | ((r >> 6) & 0x3F) as u8);
        out.push(0x80 | (r & 0x3F) as u8);
    }
}

/// Encodes a code-point sequence as WTF-8.
pub(crate) fn runes_to_bytes(runes: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(runes.len());
    for &r in runes {
        append_rune(&mut out, r);
    }
    out
}

/// Appends a code-point sequence to `out` as WTF-8.
pub(crate) fn append_runes(out: &mut Vec<u8>, runes: &[u32]) {
    for &r in runes {
        append_rune(out, r);
    }
}

/// Reports whether `r` is JavaScript whitespace (`\s`) for the subset the
/// reference treats as whitespace.
pub(crate) fn is_js_space(r: u32) -> bool {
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

/// First code point of a non-empty sequence, or zero.
pub(crate) fn first_rune(s: &[u32]) -> u32 {
    s.first().copied().unwrap_or(0)
}

/// Finds the first occurrence of `r` in `s`.
pub(crate) fn index_rune(s: &[u32], r: u32) -> Option<usize> {
    s.iter().position(|&c| c == r)
}

/// Finds the first occurrence of `r` at or after `from`.
pub(crate) fn index_rune_from(s: &[u32], r: u32, from: usize) -> Option<usize> {
    if from >= s.len() {
        return None;
    }
    s[from..].iter().position(|&c| c == r).map(|p| p + from)
}

/// Finds the last occurrence of `r` in `s`.
pub(crate) fn last_index_rune(s: &[u32], r: u32) -> Option<usize> {
    s.iter().rposition(|&c| c == r)
}

/// Finds the first occurrence of the sequence `pat` in `s`.
pub(crate) fn index_seq(s: &[u32], pat: &[u32]) -> Option<usize> {
    if pat.is_empty() {
        return Some(0);
    }
    if pat.len() > s.len() {
        return None;
    }
    let first = pat[0];
    let mut i = 0;
    while i + pat.len() <= s.len() {
        if s[i] == first && s[i..i + pat.len()] == *pat {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Finds the last occurrence of the sequence `pat` in `s` (possibly
/// overlapping, as JavaScript's `lastIndexOf` does).
pub(crate) fn last_index_seq(s: &[u32], pat: &[u32]) -> Option<usize> {
    if pat.is_empty() {
        return Some(s.len());
    }
    if pat.len() > s.len() {
        return None;
    }
    let mut i = s.len() - pat.len() + 1;
    while i > 0 {
        i -= 1;
        if s[i..i + pat.len()] == *pat {
            return Some(i);
        }
    }
    None
}

/// JavaScript `substring` slicing with clamping and swapping.
pub(crate) fn sub_clamped(s: &[u32], a: i64, b: i64) -> &[u32] {
    let len = s.len() as i64;
    let mut a = a.clamp(0, len);
    let mut b = b.clamp(0, len);
    if a > b {
        std::mem::swap(&mut a, &mut b);
    }
    &s[a as usize..b as usize]
}

/// Canonicalizes text for case-insensitive comparison the way `datetime.js`
/// does: ASCII upper-cases directly; other code points use a single-code-point
/// upper-case mapping unless that would turn a non-ASCII character into ASCII.
pub(crate) fn canonicalize(rs: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(rs.len());
    for &r in rs {
        if r < 128 {
            if (b'a' as u32..=b'z' as u32).contains(&r) {
                out.push(r - 32);
            } else {
                out.push(r);
            }
        } else if let Some(ch) = char::from_u32(r) {
            let mut it = ch.to_uppercase();
            let first = it.next();
            if let Some(u) = first
                && it.next().is_none()
                && !(r >= 128 && (u as u32) < 128)
            {
                out.push(u as u32);
            } else {
                out.push(r);
            }
        } else {
            out.push(r);
        }
    }
    out
}
