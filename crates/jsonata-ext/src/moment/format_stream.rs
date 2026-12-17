//! Allocation-free streaming view of an expanded moment format picture and
//! the format token matcher shared by formatting and parsing.

pub(crate) const LOOKAHEAD: usize = 10;

/// Length in bytes of a JavaScript line terminator at the start of `b`.
/// Moment's `formattingTokens` regex uses `.`, which does not match these, so
/// they are dropped outside bracket literals.
pub(crate) fn line_terminator_len(b: &[u8]) -> usize {
    match b.first() {
        Some(b'\n' | b'\r') => 1,
        Some(0xE2) if b.get(1) == Some(&0x80) && matches!(b.get(2), Some(0xA8 | 0xA9)) => 3,
        _ => 0,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FormatStream<'a> {
    src: &'a [u8],
    pos: usize,
    pending: &'a [u8],
    pending_pos: usize,
}

impl<'a> FormatStream<'a> {
    pub(crate) fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            pos: 0,
            pending: &[],
            pending_pos: 0,
        }
    }

    pub(crate) fn next_byte(&mut self) -> Option<u8> {
        loop {
            if let Some(&byte) = self.pending.get(self.pending_pos) {
                self.pending_pos += 1;
                return Some(byte);
            }
            let &byte = self.src.get(self.pos)?;
            if byte == b'[' {
                if let Some(close) = find_bracket_close(self.src, self.pos) {
                    self.pending = &self.src[self.pos..=close];
                    self.pending_pos = 0;
                    self.pos = close + 1;
                    continue;
                }
                self.pos += 1;
                return Some(b'[');
            }
            if byte == b'\\' {
                if let Some((len, _)) = match_long_token(&self.src[self.pos + 1..]) {
                    let end = self.pos + 1 + len;
                    self.pending = &self.src[self.pos..end];
                    self.pending_pos = 0;
                    self.pos = end;
                    continue;
                }
                self.pos += 1;
                return Some(b'\\');
            }
            if let Some((len, replacement)) = match_long_token(&self.src[self.pos..]) {
                self.pending = replacement;
                self.pending_pos = 0;
                self.pos += len;
                continue;
            }
            self.pos += 1;
            return Some(byte);
        }
    }

    pub(crate) fn advance(&mut self, count: usize) {
        for _ in 0..count {
            if self.next_byte().is_none() {
                break;
            }
        }
    }

    pub(crate) fn fill_lookahead(&self, buf: &mut [u8; LOOKAHEAD]) -> usize {
        let mut copy = *self;
        let mut filled = 0;
        while filled < buf.len() {
            match copy.next_byte() {
                Some(byte) => {
                    buf[filled] = byte;
                    filled += 1;
                }
                None => break,
            }
        }
        filled
    }

    /// Scans a bracket token starting at the current `[` byte in the expanded
    /// stream. Returns the token length in expanded bytes; 1 means the opening
    /// bracket had no closing bracket before the next `[` (or end).
    pub(crate) fn bracket_token_len(&self) -> usize {
        let mut cursor = *self;
        let Some(first) = cursor.next_byte() else {
            return 0;
        };
        if first != b'[' {
            return 0;
        }
        let mut index = 1usize;
        let mut last_close = None;
        while let Some(byte) = cursor.next_byte() {
            if byte == b'[' {
                break;
            }
            if byte == b']' {
                last_close = Some(index);
            }
            index += 1;
        }
        match last_close {
            Some(close) => close + 1,
            None => 1,
        }
    }

    pub(crate) fn copy_after_prefix(&self, prefix_bytes: usize, count: usize, out: &mut Vec<u8>) {
        let mut cursor = *self;
        cursor.advance(prefix_bytes);
        let mut left = count;
        while left > 0 {
            match cursor.next_byte() {
                Some(byte) => {
                    out.push(byte);
                    left -= 1;
                }
                None => break,
            }
        }
    }

    pub(crate) fn collect_without_backslash(
        &self,
        prefix_bytes: usize,
        count: usize,
        out: &mut Vec<u8>,
    ) {
        let mut cursor = *self;
        cursor.advance(prefix_bytes);
        let mut left = count;
        while left > 0 {
            match cursor.next_byte() {
                Some(b'\\') => {}
                Some(byte) => out.push(byte),
                None => break,
            }
            left -= 1;
        }
    }
}

fn find_bracket_close(src: &[u8], open: usize) -> Option<usize> {
    let mut next = open + 1;
    while let Some(&byte) = src.get(next) {
        if byte == b'[' {
            break;
        }
        next += 1;
    }
    let mut index = next;
    while index > open + 1 {
        index -= 1;
        if src.get(index) == Some(&b']') {
            return Some(index);
        }
    }
    None
}

fn match_long_token(b: &[u8]) -> Option<(usize, &'static [u8])> {
    let first = *b.first()?;
    if first == b'L' {
        if b.len() >= 3 && b[1] == b'T' && b[2] == b'S' {
            return Some((3, b"h:mm:ss A"));
        }
        if b.len() >= 2 && b[1] == b'T' {
            return Some((2, b"h:mm A"));
        }
        let mut len = 1;
        while len < 4 && b.get(len) == Some(&b'L') {
            len += 1;
        }
        let replacement: &'static [u8] = match len {
            1 => b"MM/DD/YYYY",
            2 => b"MMMM D, YYYY",
            3 => b"MMMM D, YYYY h:mm A",
            _ => b"dddd, MMMM D, YYYY h:mm A",
        };
        return Some((len, replacement));
    }
    if first == b'l' {
        let mut len = 1;
        while len < 4 && b.get(len) == Some(&b'l') {
            len += 1;
        }
        let replacement: &'static [u8] = match len {
            1 => b"M/D/YYYY",
            2 => b"MMM D, YYYY",
            3 => b"MMM D, YYYY h:mm A",
            _ => b"ddd, MMM D, YYYY h:mm A",
        };
        return Some((len, replacement));
    }
    None
}

/// Length of the next formatting token starting at `b[0]`, mirroring
/// moment's `formattingTokens` alternatives.
pub(crate) fn match_token_len(b: &[u8]) -> usize {
    let n = b.len();
    if n == 0 {
        return 0;
    }
    let c = b[0];
    if (c == b'H' || c == b'h') && n >= 3 && b[1] == b'm' && b[2] == b'm' {
        if n >= 5 && b[3] == b's' && b[4] == b's' {
            return 5;
        }
        return 3;
    }
    match c {
        b'M' => {
            if n >= 2 && b[1] == b'o' {
                return 2;
            }
            let mut len = 1;
            while len < 4 && b.get(len) == Some(&b'M') {
                len += 1;
            }
            len
        }
        b'D' => {
            if n >= 4 && b[1] == b'D' && b[2] == b'D' && b[3] == b'o' {
                return 4;
            }
            if n >= 2 && b[1] == b'o' {
                return 2;
            }
            let mut len = 1;
            while len < 4 && b.get(len) == Some(&b'D') {
                len += 1;
            }
            len
        }
        b'd' => {
            if n >= 2 && b[1] == b'o' {
                return 2;
            }
            let mut len = 1;
            while len < 4 && b.get(len) == Some(&b'd') {
                len += 1;
            }
            len
        }
        b'w' => {
            if n >= 2 && matches!(b[1], b'o' | b'w' | b'|') {
                2
            } else {
                1
            }
        }
        b'W' => {
            if n >= 2 && matches!(b[1], b'o' | b'W' | b'|') {
                2
            } else {
                1
            }
        }
        b'Q' => {
            if n >= 2 && b[1] == b'o' {
                2
            } else {
                1
            }
        }
        b'N' => {
            let mut len = 1;
            while len < 5 && b.get(len) == Some(&b'N') {
                len += 1;
            }
            len
        }
        b'Y' => {
            let mut len = 1;
            while len < 6 && b.get(len) == Some(&b'Y') {
                len += 1;
            }
            if len == 3 { 2 } else { len }
        }
        b'y' => {
            if n >= 2 && b[1] == b'o' {
                return 2;
            }
            let mut len = 1;
            while len < 4 && b.get(len) == Some(&b'y') {
                len += 1;
            }
            len
        }
        b'g' => {
            let mut len = 1;
            while len < 5 && b.get(len) == Some(&b'g') {
                len += 1;
            }
            if len >= 4 {
                len
            } else if len >= 2 {
                2
            } else {
                1
            }
        }
        b'G' => {
            let mut len = 1;
            while len < 5 && b.get(len) == Some(&b'G') {
                len += 1;
            }
            if len >= 4 {
                len
            } else if len >= 2 {
                2
            } else {
                1
            }
        }
        b'e' | b'E' | b'a' | b'A' | b'x' | b'X' => 1,
        b'h' | b'H' | b'k' | b'm' | b's' => {
            if n >= 2 && b[1] == c {
                2
            } else {
                1
            }
        }
        b'S' => {
            let mut len = 1;
            while len < 9 && b.get(len) == Some(&b'S') {
                len += 1;
            }
            len
        }
        b'z' => {
            if n >= 2 && b[1] == b'z' {
                2
            } else {
                1
            }
        }
        b'Z' if n >= 2 && b[1] == b'Z' => 2,
        _ => 1,
    }
}
