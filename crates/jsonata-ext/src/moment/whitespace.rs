//! Whitespace helpers shared by the ISO and V8 legacy date parsers.

pub(crate) fn is_ws_byte(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
}

/// Length of a JavaScript whitespace character at `b[i]`, for the common
/// UTF-8 sequences V8's legacy date tokenizer treats as whitespace.
pub(crate) fn v8_white_len(b: &[u8], i: usize) -> usize {
    let Some(&c) = b.get(i) else {
        return 0;
    };
    if is_ws_byte(c) {
        return 1;
    }
    let n = b.len();
    if c == 0xC2 && i + 1 < n && b.get(i + 1) == Some(&0xA0) {
        return 2;
    }
    if c == 0xE1 && i + 2 < n && b.get(i + 1) == Some(&0x9A) && b.get(i + 2) == Some(&0x80) {
        return 3;
    }
    if c == 0xE2 && i + 2 < n {
        let c1 = b.get(i + 1).copied().unwrap_or(0);
        let c2 = b.get(i + 2).copied().unwrap_or(0);
        if (c1 == 0x80 && ((0x80..=0x8A).contains(&c2) || c2 == 0xA8 || c2 == 0xA9 || c2 == 0xAF))
            || (c1 == 0x81 && c2 == 0x9F)
        {
            return 3;
        }
    }
    if c == 0xE3 && i + 2 < n && b.get(i + 1) == Some(&0x80) && b.get(i + 2) == Some(&0x80) {
        return 3;
    }
    if c == 0xEF && i + 2 < n && b.get(i + 1) == Some(&0xBB) && b.get(i + 2) == Some(&0xBF) {
        return 3;
    }
    0
}
