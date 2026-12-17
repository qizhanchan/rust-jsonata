//! Byte/WTF-8 helpers and small shared utilities.

/// Decodes one WTF-8 code point at `i`. Malformed bytes yield U+FFFD with size 1.
pub(crate) fn decode_wtf8(bytes: &[u8], i: usize) -> (u32, usize) {
    let Some(&b0) = bytes.get(i) else {
        return (0xFFFD, 0);
    };
    if b0 < 0x80 {
        return (u32::from(b0), 1);
    }
    if b0 == 0xED && i + 2 < bytes.len() {
        let b1 = bytes[i + 1];
        let b2 = bytes[i + 2];
        if (0xA0..=0xBF).contains(&b1) && b2 & 0xC0 == 0x80 {
            let cp =
                (u32::from(b0 & 0x0F) << 12) | (u32::from(b1 & 0x3F) << 6) | u32::from(b2 & 0x3F);
            return (cp, 3);
        }
    }
    if (0xC2..=0xDF).contains(&b0) {
        if let Some(&b1) = bytes.get(i + 1)
            && b1 & 0xC0 == 0x80
        {
            let cp = (u32::from(b0 & 0x1F) << 6) | u32::from(b1 & 0x3F);
            return (cp, 2);
        }
    } else if (0xE0..=0xEF).contains(&b0) {
        if let (Some(&b1), Some(&b2)) = (bytes.get(i + 1), bytes.get(i + 2))
            && b1 & 0xC0 == 0x80
            && b2 & 0xC0 == 0x80
        {
            let cp =
                (u32::from(b0 & 0x0F) << 12) | (u32::from(b1 & 0x3F) << 6) | u32::from(b2 & 0x3F);
            if !(0xD800..=0xDFFF).contains(&cp) {
                return (cp, 3);
            }
        }
    } else if (0xF0..=0xF4).contains(&b0)
        && let (Some(&b1), Some(&b2), Some(&b3)) =
            (bytes.get(i + 1), bytes.get(i + 2), bytes.get(i + 3))
        && b1 & 0xC0 == 0x80
        && b2 & 0xC0 == 0x80
        && b3 & 0xC0 == 0x80
    {
        let cp = (u32::from(b0 & 0x07) << 18)
            | (u32::from(b1 & 0x3F) << 12)
            | (u32::from(b2 & 0x3F) << 6)
            | u32::from(b3 & 0x3F);
        if (0x10000..=0x10FFFF).contains(&cp) {
            return (cp, 4);
        }
    }
    (0xFFFD, 1)
}

/// Encodes a code point (including lone surrogates) as WTF-8.
pub(crate) fn encode_wtf8(r: u32, out: &mut Vec<u8>) {
    if r < 0x80 {
        out.push(r as u8);
    } else if r < 0x800 {
        out.push((0xC0 | (r >> 6)) as u8);
        out.push((0x80 | (r & 0x3F)) as u8);
    } else if r < 0x10000 {
        out.push((0xE0 | (r >> 12)) as u8);
        out.push((0x80 | ((r >> 6) & 0x3F)) as u8);
        out.push((0x80 | (r & 0x3F)) as u8);
    } else {
        out.push((0xF0 | ((r >> 18) & 0x07)) as u8);
        out.push((0x80 | ((r >> 12) & 0x3F)) as u8);
        out.push((0x80 | ((r >> 6) & 0x3F)) as u8);
        out.push((0x80 | (r & 0x3F)) as u8);
    }
}

pub(crate) fn push_char(ch: char, out: &mut Vec<u8>) {
    let mut buf = [0u8; 4];
    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
}

pub(crate) fn code_point_len(bytes: &[u8]) -> usize {
    let mut n = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let (_, sz) = decode_wtf8(bytes, i);
        let sz = sz.max(1);
        i += sz;
        n += 1;
    }
    n
}

pub(crate) fn code_point_offset(bytes: &[u8], cp: usize) -> usize {
    let mut i = 0usize;
    let mut seen = 0usize;
    while i < bytes.len() && seen < cp {
        let (_, sz) = decode_wtf8(bytes, i);
        let sz = sz.max(1);
        i += sz;
        seen += 1;
    }
    i
}

pub(crate) fn utf16_len(bytes: &[u8], start: usize, end: usize) -> usize {
    let end = end.min(bytes.len());
    let mut units = 0usize;
    let mut i = start;
    while i < end {
        let (r, sz) = decode_wtf8(bytes, i);
        let sz = sz.max(1);
        units += if r >= 0x10000 { 2 } else { 1 };
        i += sz;
        if sz == 0 {
            break;
        }
    }
    units
}

pub(crate) fn utf16_units_to_byte(bytes: &[u8], units: usize) -> usize {
    let mut seen = 0usize;
    let mut i = 0usize;
    while i < bytes.len() && seen < units {
        let (r, sz) = decode_wtf8(bytes, i);
        let sz = sz.max(1);
        let add = if r >= 0x10000 { 2 } else { 1 };
        if seen + add > units {
            return i;
        }
        seen += add;
        i += sz;
    }
    i
}

/// Finds `needle` in `hay` starting at byte offset `from`.
pub(crate) fn bytes_index(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= hay.len()).then_some(from);
    }
    if from > hay.len() || hay.len() - from < needle.len() {
        return None;
    }
    memchr::memmem::find(&hay[from..], needle).map(|i| from + i)
}

/// A deterministic 64-bit hash for temporary lookup tables.
pub(crate) fn hash_bytes(bytes: &[u8]) -> u64 {
    use std::hash::BuildHasher;
    use std::sync::OnceLock;
    static STATE: OnceLock<foldhash::fast::RandomState> = OnceLock::new();
    let state = STATE.get_or_init(foldhash::fast::RandomState::default);
    state.hash_one(bytes)
}

pub(crate) fn hash_mix(a: u64, b: u64) -> u64 {
    a ^ b
        .wrapping_add(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(a << 6)
        .wrapping_add(a >> 2)
}
