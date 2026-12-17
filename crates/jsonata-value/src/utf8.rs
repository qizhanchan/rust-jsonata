//! UTF-8, WTF-8 and UTF-16 helpers.
//!
//! Strings may contain lone UTF-16 surrogates encoded in WTF-8, so all
//! operations work on bytes rather than `&str`.

/// Bytes that can appear verbatim inside a JSON string literal and can be
/// copied without escaping or WTF-8 validation.
pub(crate) const JSON_PLAIN: [bool; 256] = {
    let mut table = [false; 256];
    let mut i = 0usize;
    while i < 256 {
        table[i] = i >= 0x20 && i < 0x80 && i != b'"' as usize && i != b'\\' as usize;
        i += 1;
    }
    table
};

/// Decodes one strict UTF-8 scalar value starting at `i`.
///
/// Returns `None` for truncated, overlong, surrogate, out-of-range or
/// malformed sequences, matching Go's `utf8.DecodeRune` failure case.
pub(crate) fn decode_utf8_one(bytes: &[u8], i: usize) -> Option<(u32, usize)> {
    let b0 = *bytes.get(i)?;
    if b0 < 0x80 {
        return Some((u32::from(b0), 1));
    }
    if (0xC2..=0xDF).contains(&b0) {
        let b1 = *bytes.get(i + 1)?;
        if b1 & 0xC0 != 0x80 {
            return None;
        }
        let cp = (u32::from(b0 & 0x1F) << 6) | u32::from(b1 & 0x3F);
        return Some((cp, 2));
    }
    if (0xE0..=0xEF).contains(&b0) {
        let b1 = *bytes.get(i + 1)?;
        let b2 = *bytes.get(i + 2)?;
        if b1 & 0xC0 != 0x80 || b2 & 0xC0 != 0x80 {
            return None;
        }
        let lo = if b0 == 0xE0 { 0xA0 } else { 0x80 };
        let hi = if b0 == 0xED { 0x9F } else { 0xBF };
        if b1 < lo || b1 > hi {
            return None;
        }
        let cp = (u32::from(b0 & 0x0F) << 12) | (u32::from(b1 & 0x3F) << 6) | u32::from(b2 & 0x3F);
        return Some((cp, 3));
    }
    if (0xF0..=0xF4).contains(&b0) {
        let b1 = *bytes.get(i + 1)?;
        let b2 = *bytes.get(i + 2)?;
        let b3 = *bytes.get(i + 3)?;
        if b1 & 0xC0 != 0x80 || b2 & 0xC0 != 0x80 || b3 & 0xC0 != 0x80 {
            return None;
        }
        let lo = if b0 == 0xF0 { 0x90 } else { 0x80 };
        let hi = if b0 == 0xF4 { 0x8F } else { 0xBF };
        if b1 < lo || b1 > hi {
            return None;
        }
        let cp = (u32::from(b0 & 0x07) << 18)
            | (u32::from(b1 & 0x3F) << 12)
            | (u32::from(b2 & 0x3F) << 6)
            | u32::from(b3 & 0x3F);
        return Some((cp, 4));
    }
    None
}

/// Decodes one WTF-8 code point starting at `i`.
///
/// Surrogate code points encoded as three bytes are accepted; malformed bytes
/// yield U+FFFD with a size of one so callers always make progress.
pub(crate) fn decode_wtf8_one(bytes: &[u8], i: usize) -> (u32, usize) {
    if i >= bytes.len() {
        return (0xFFFD, 1);
    }
    let b0 = bytes[i];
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
    match decode_utf8_one(bytes, i) {
        Some((cp, size)) => (cp, size),
        None => (0xFFFD, 1),
    }
}

/// Encodes a code point (including a lone surrogate) as WTF-8 into `buf`.
pub(crate) fn encode_wtf8(cp: u32, buf: &mut [u8; 4]) -> usize {
    if cp < 0x80 {
        buf[0] = cp as u8;
        1
    } else if cp < 0x800 {
        buf[0] = (0xC0 | (cp >> 6)) as u8;
        buf[1] = (0x80 | (cp & 0x3F)) as u8;
        2
    } else if cp < 0x10000 {
        buf[0] = (0xE0 | (cp >> 12)) as u8;
        buf[1] = (0x80 | ((cp >> 6) & 0x3F)) as u8;
        buf[2] = (0x80 | (cp & 0x3F)) as u8;
        3
    } else {
        buf[0] = (0xF0 | (cp >> 18)) as u8;
        buf[1] = (0x80 | ((cp >> 12) & 0x3F)) as u8;
        buf[2] = (0x80 | ((cp >> 6) & 0x3F)) as u8;
        buf[3] = (0x80 | (cp & 0x3F)) as u8;
        4
    }
}

/// Reports whether any byte looks like the start of a four-byte sequence.
pub(crate) fn has_four_byte(bytes: &[u8]) -> bool {
    bytes.iter().any(|&b| b >= 0xF0)
}

/// Lexicographic byte comparison.
pub(crate) fn cmp_bytes(a: &[u8], b: &[u8]) -> i32 {
    match a.cmp(b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

/// Iterator over the UTF-16 code units of a WTF-8 byte slice.
pub(crate) struct Utf16Units<'a> {
    bytes: &'a [u8],
    pos: usize,
    pending: Option<u16>,
}

impl<'a> Utf16Units<'a> {
    /// Creates an iterator over `bytes`.
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Utf16Units {
            bytes,
            pos: 0,
            pending: None,
        }
    }
}

impl Iterator for Utf16Units<'_> {
    type Item = u16;

    fn next(&mut self) -> Option<u16> {
        if let Some(unit) = self.pending.take() {
            return Some(unit);
        }
        if self.pos >= self.bytes.len() {
            return None;
        }
        let (cp, size) = decode_wtf8_one(self.bytes, self.pos);
        self.pos += size;
        if cp >= 0x10000 {
            let u = cp - 0x10000;
            let high = 0xD800 + ((u >> 10) & 0x3FF);
            let low = 0xDC00 + (u & 0x3FF);
            self.pending = Some(low as u16);
            Some(high as u16)
        } else {
            Some(cp as u16)
        }
    }
}

/// Compares two WTF-8 strings by UTF-16 code unit order.
pub(crate) fn cmp_utf16(a: &[u8], b: &[u8]) -> i32 {
    if !has_four_byte(a) && !has_four_byte(b) {
        return cmp_bytes(a, b);
    }
    let mut ia = Utf16Units::new(a);
    let mut ib = Utf16Units::new(b);
    loop {
        match (ia.next(), ib.next()) {
            (Some(x), Some(y)) => {
                if x < y {
                    return -1;
                }
                if x > y {
                    return 1;
                }
            }
            (Some(_), None) => return 1,
            (None, Some(_)) => return -1,
            (None, None) => return 0,
        }
    }
}
