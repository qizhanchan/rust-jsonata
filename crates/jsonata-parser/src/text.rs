//! Text pool and WTF-8 / UTF-16 conversion helpers.
//!
//! All string-like data inside a [`Program`](crate::Program) is either a
//! [`TextRef`] into the program's byte pool or a [`Symbol`](crate::Symbol)
//! whose bytes live in that same pool. Bytes are UTF-8 with lone surrogates
//! encoded as WTF-8, so reading them never loses data and never allocates.

/// A range of bytes in a [`Program`](crate::Program)'s text pool.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextRef {
    /// Byte offset in the program text pool.
    pub off: u32,
    /// Byte length.
    pub len: u32,
}

impl TextRef {
    /// Creates a handle from raw parts.
    pub const fn new(off: u32, len: u32) -> Self {
        TextRef { off, len }
    }

    /// Returns the byte length.
    pub const fn len(self) -> usize {
        self.len as usize
    }

    /// Reports whether the text is empty.
    pub const fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// Append-only byte pool used while building a program.
#[derive(Debug, Default)]
pub(crate) struct TextPool {
    bytes: Vec<u8>,
}

impl TextPool {
    pub(crate) fn new() -> Self {
        TextPool { bytes: Vec::new() }
    }

    pub(crate) fn add(&mut self, data: &[u8]) -> TextRef {
        let Some(off) = u32::try_from(self.bytes.len()).ok() else {
            return TextRef::default();
        };
        let Some(len) = u32::try_from(data.len()).ok() else {
            return TextRef::default();
        };
        self.bytes.extend_from_slice(data);
        TextRef { off, len }
    }

    pub(crate) fn add_units(&mut self, units: &[u16]) -> TextRef {
        let mut tmp = Vec::new();
        push_units_wtf8(units, &mut tmp);
        self.add(&tmp)
    }

    pub(crate) fn get(&self, r: TextRef) -> &[u8] {
        let Some(start) = (r.off as usize).checked_add(0) else {
            return &[];
        };
        let Some(end) = start.checked_add(r.len as usize) else {
            return &[];
        };
        self.bytes.get(start..end).unwrap_or(&[])
    }

    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Decodes one WTF-8 code point, accepting encoded lone surrogates.
///
/// Malformed bytes yield U+FFFD with size one so callers always make progress,
/// matching the failure mode of the decoder used by the reference port.
pub(crate) fn decode_wtf8_at(bytes: &[u8], i: usize) -> (u32, usize) {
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

/// Converts UTF-8/WTF-8 bytes to UTF-16 code units.
pub(crate) fn source_to_units(src: &[u8]) -> Vec<u16> {
    let mut out = Vec::with_capacity(src.len());
    let mut i = 0usize;
    while i < src.len() {
        let (r, size) = decode_wtf8_at(src, i);
        let size = if size == 0 { 1 } else { size };
        i = i.saturating_add(size);
        if r >= 0x10000 {
            let u = r - 0x10000;
            out.push((0xD800 + (u >> 10)) as u16);
            out.push((0xDC00 + (u & 0x3FF)) as u16);
        } else {
            out.push(r as u16);
        }
    }
    out
}

fn push_unit(out: &mut Vec<u8>, u: u16) {
    if u < 0x80 {
        out.push(u as u8);
    } else if u < 0x800 {
        out.push((0xC0 | (u >> 6)) as u8);
        out.push((0x80 | (u & 0x3F)) as u8);
    } else {
        out.push((0xE0 | (u >> 12)) as u8);
        out.push((0x80 | ((u >> 6) & 0x3F)) as u8);
        out.push((0x80 | (u & 0x3F)) as u8);
    }
}

/// Encodes UTF-16 code units as WTF-8 bytes, pairing valid surrogates.
pub(crate) fn push_units_wtf8(units: &[u16], out: &mut Vec<u8>) {
    let mut i = 0usize;
    while i < units.len() {
        let u = units[i];
        if (0xD800..=0xDBFF).contains(&u) && i + 1 < units.len() {
            let lo = units[i + 1];
            if (0xDC00..=0xDFFF).contains(&lo) {
                let r = 0x10000 + ((u32::from(u) - 0xD800) << 10) + (u32::from(lo) - 0xDC00);
                out.push((0xF0 | ((r >> 18) & 0x07)) as u8);
                out.push((0x80 | ((r >> 12) & 0x3F)) as u8);
                out.push((0x80 | ((r >> 6) & 0x3F)) as u8);
                out.push((0x80 | (r & 0x3F)) as u8);
                i += 2;
                continue;
            }
        }
        push_unit(out, u);
        i += 1;
    }
}

/// Converts one UTF-16 code unit to WTF-8.
pub(crate) fn unit_to_wtf8(u: u16) -> Vec<u8> {
    let mut out = Vec::new();
    push_unit(&mut out, u);
    out
}

/// Converts `units[start..end]` to WTF-8.
pub(crate) fn units_slice_wtf8(units: &[u16], start: usize, end: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(slice) = units.get(start..end) {
        push_units_wtf8(slice, &mut out);
    }
    out
}
