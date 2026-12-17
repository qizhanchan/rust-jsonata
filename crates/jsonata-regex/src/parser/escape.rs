//! Escape and character-class parsing.

use super::*;

enum Escape {
    Char(u32),
    Digit,
    NotDigit,
    Space,
    NotSpace,
    Word,
    NotWord,
    WordBoundary,
    NotWordBoundary,
    Backref(usize),
}

enum ClassAtom {
    Rune(u32),
    Item(ClassItem),
}

impl<'a> Parser<'a> {
    fn read_hex(&mut self, n: usize) -> Option<u32> {
        let end = self.i.checked_add(n)?;
        if end > self.src.len() {
            return None;
        }
        let mut v = 0u32;
        for k in 0..n {
            let c = *self.src.get(self.i + k)?;
            if !is_hex_digit(c) {
                return None;
            }
            v = v.checked_mul(16)?.checked_add(hex_val(c))?;
        }
        self.i = end;
        Some(v)
    }

    fn read_two_hex(&mut self) -> Option<u32> {
        let a = *self.src.get(self.i)?;
        let b = *self.src.get(self.i + 1)?;
        if !is_hex_digit(a) || !is_hex_digit(b) {
            return None;
        }
        self.i += 2;
        Some(hex_val(a) * 16 + hex_val(b))
    }

    /// Parses a legacy octal escape; `self.i` points at its first digit.
    fn parse_legacy_octal(&mut self) -> u32 {
        let Some(&first) = self.src.get(self.i) else {
            return 0;
        };
        self.i += 1;
        let mut v = u32::from(first.wrapping_sub(b'0'));
        let extra = if v <= 3 { 2 } else { 1 };
        for _ in 0..extra {
            let Some(&c) = self.src.get(self.i) else {
                break;
            };
            if (b'0'..=b'7').contains(&c) {
                v = v * 8 + u32::from(c - b'0');
                self.i += 1;
            } else {
                break;
            }
        }
        v
    }

    fn parse_numeric_escape(&mut self, first: u8, in_class: bool) -> Result<Escape, Error> {
        if first == b'0' {
            if self.flags.unicode {
                if matches!(self.peek(), Some(c) if is_ascii_digit(c)) {
                    return Err(self.err("invalid decimal escape"));
                }
                return Ok(Escape::Char(0));
            }
            self.i -= 1;
            return Ok(Escape::Char(self.parse_legacy_octal()));
        }
        if in_class {
            if self.flags.unicode {
                return Err(self.err("invalid class escape"));
            }
            if first <= b'7' {
                self.i -= 1;
                return Ok(Escape::Char(self.parse_legacy_octal()));
            }
            return Ok(Escape::Char(u32::from(first)));
        }
        let start = self.i - 1;
        let mut v: u64 = u64::from(first - b'0');
        while let Some(c) = self.peek() {
            if !is_ascii_digit(c) {
                break;
            }
            let digit = u64::from(c - b'0');
            v = v.saturating_mul(10).saturating_add(digit);
            self.i += 1;
        }
        if self.flags.unicode {
            if v == 0 || v > self.total_groups as u64 {
                return Err(self.err("invalid backreference in unicode mode"));
            }
            return Ok(Escape::Backref(v as usize));
        }
        if v > 0 && v <= self.total_groups as u64 {
            return Ok(Escape::Backref(v as usize));
        }
        self.i = start;
        if first <= b'7' {
            Ok(Escape::Char(self.parse_legacy_octal()))
        } else {
            self.i += 1;
            Ok(Escape::Char(u32::from(first)))
        }
    }

    fn parse_escape_rune(&mut self, in_class: bool) -> Result<Escape, Error> {
        if self.at_end() {
            return Err(self.err("\\ at end of pattern"));
        }
        let c = self.src.get(self.i).copied().unwrap_or_default();
        self.i += 1;
        match c {
            b'd' => Ok(Escape::Digit),
            b'D' => Ok(Escape::NotDigit),
            b's' => Ok(Escape::Space),
            b'S' => Ok(Escape::NotSpace),
            b'w' => Ok(Escape::Word),
            b'W' => Ok(Escape::NotWord),
            b'b' => Ok(Escape::WordBoundary),
            b'B' => {
                if in_class && !self.flags.unicode {
                    Ok(Escape::Char(u32::from(b'B')))
                } else {
                    Ok(Escape::NotWordBoundary)
                }
            }
            b't' => Ok(Escape::Char(0x09)),
            b'n' => Ok(Escape::Char(0x0A)),
            b'v' => Ok(Escape::Char(0x0B)),
            b'f' => Ok(Escape::Char(0x0C)),
            b'r' => Ok(Escape::Char(0x0D)),
            b'c' => {
                if let Some(&next) = self.src.get(self.i) {
                    if next.is_ascii_alphabetic() {
                        self.i += 1;
                        let v = if next.is_ascii_lowercase() {
                            next - b'a' + 1
                        } else {
                            next - b'A' + 1
                        };
                        return Ok(Escape::Char(u32::from(v)));
                    }
                    if in_class && !self.flags.unicode && (next.is_ascii_digit() || next == b'_') {
                        self.i += 1;
                        return Ok(Escape::Char(u32::from(next & 0x1F)));
                    }
                }
                if self.flags.unicode {
                    return Err(self.err("invalid \\c escape"));
                }
                // Annex B: a non-control \c is a literal backslash; the
                // following character is parsed separately.
                self.i -= 1;
                Ok(Escape::Char(u32::from(b'\\')))
            }
            b'x' => {
                if let Some(v) = self.read_two_hex() {
                    return Ok(Escape::Char(v));
                }
                if self.flags.unicode {
                    return Err(self.err("invalid \\x escape"));
                }
                Ok(Escape::Char(u32::from(b'x')))
            }
            b'u' => {
                if self.flags.unicode && self.peek() == Some(b'{') {
                    self.i += 1;
                    let mut v = 0u32;
                    let mut digits = 0usize;
                    while let Some(ch) = self.peek() {
                        if ch == b'}' {
                            break;
                        }
                        if !is_hex_digit(ch) {
                            return Err(self.err("invalid \\u{} escape"));
                        }
                        v = v
                            .checked_mul(16)
                            .and_then(|x| x.checked_add(hex_val(ch)))
                            .ok_or_else(|| self.err("code point out of range in \\u{} escape"))?;
                        if v > 0x10FFFF {
                            return Err(self.err("code point out of range in \\u{} escape"));
                        }
                        digits += 1;
                        self.i += 1;
                    }
                    if digits == 0 || self.peek() != Some(b'}') {
                        return Err(self.err("invalid \\u{} escape"));
                    }
                    self.i += 1;
                    return Ok(Escape::Char(v));
                }
                let save = self.i;
                if let Some(v) = self.read_hex(4) {
                    if !self.flags.unicode
                        && (0xD800..=0xDBFF).contains(&v)
                        && self.i + 6 <= self.src.len()
                        && self.src.get(self.i) == Some(&b'\\')
                        && self.src.get(self.i + 1) == Some(&b'u')
                    {
                        let after = self.i;
                        self.i += 2;
                        if let Some(lo) = self.read_hex(4)
                            && (0xDC00..=0xDFFF).contains(&lo)
                        {
                            return Ok(Escape::Char(
                                0x10000 + (v - 0xD800) * 0x400 + (lo - 0xDC00),
                            ));
                        }
                        self.i = after;
                    }
                    return Ok(Escape::Char(v));
                }
                self.i = save;
                if self.flags.unicode {
                    return Err(self.err("invalid \\u escape"));
                }
                Ok(Escape::Char(u32::from(b'u')))
            }
            b'0'..=b'9' => self.parse_numeric_escape(c, in_class),
            b'k' => {
                if self.peek() == Some(b'<') && (self.flags.unicode || self.has_named) {
                    self.i += 1;
                    let start = self.i;
                    while let Some(ch) = self.peek() {
                        if ch == b'>' {
                            break;
                        }
                        self.i += 1;
                    }
                    if self.at_end() || self.i == start {
                        return Err(self.err("invalid named backreference"));
                    }
                    let name = self.src[start..self.i].to_vec();
                    self.i += 1;
                    match self.names.get(&name) {
                        Some(&g) => Ok(Escape::Backref(g)),
                        None => Err(self.err("unknown group name in backreference")),
                    }
                } else if self.flags.unicode {
                    Err(self.err("invalid \\k escape"))
                } else {
                    Ok(Escape::Char(u32::from(b'k')))
                }
            }
            b'p' | b'P' => {
                if self.flags.unicode {
                    Err(self.err("unicode property escapes are not supported"))
                } else {
                    Ok(Escape::Char(u32::from(c)))
                }
            }
            _ => {
                if c >= 0x80 {
                    self.i -= 1;
                    let r = self.next_rune();
                    if self.flags.unicode {
                        return Err(self.err("invalid identity escape in unicode mode"));
                    }
                    return Ok(Escape::Char(r));
                }
                if self.flags.unicode {
                    let ok = matches!(
                        c,
                        b'^' | b'$'
                            | b'\\'
                            | b'.'
                            | b'*'
                            | b'+'
                            | b'?'
                            | b'('
                            | b')'
                            | b'['
                            | b']'
                            | b'{'
                            | b'}'
                            | b'|'
                            | b'/'
                    ) || (c == b'-' && in_class);
                    if !ok {
                        return Err(self.err("invalid identity escape in unicode mode"));
                    }
                }
                Ok(Escape::Char(u32::from(c)))
            }
        }
    }

    fn single_item_class(&mut self, item: ClassItem) -> NodeId {
        let id = self.classes.len();
        self.classes.push(Class {
            neg: false,
            items: vec![item],
        });
        self.add(Node::Class(id))
    }

    pub(super) fn parse_escape_atom(&mut self) -> Result<NodeId, Error> {
        Ok(match self.parse_escape_rune(false)? {
            Escape::Char(r) => self.add(Node::Char(r)),
            Escape::Digit => self.single_item_class(ClassItem::Digit),
            Escape::NotDigit => self.single_item_class(ClassItem::NotDigit),
            Escape::Space => self.single_item_class(ClassItem::Space),
            Escape::NotSpace => self.single_item_class(ClassItem::NotSpace),
            Escape::Word => self.single_item_class(ClassItem::Word),
            Escape::NotWord => self.single_item_class(ClassItem::NotWord),
            Escape::WordBoundary => self.add(Node::Assert(AssertKind::WordBoundary)),
            Escape::NotWordBoundary => self.add(Node::Assert(AssertKind::NotWordBoundary)),
            Escape::Backref(g) => {
                if g == 0 || g > 100_000 {
                    return Err(self.err("invalid backreference"));
                }
                self.add(Node::Backref(g))
            }
        })
    }

    fn parse_class_escape(&mut self) -> Result<ClassAtom, Error> {
        Ok(match self.parse_escape_rune(true)? {
            Escape::Char(r) => ClassAtom::Rune(r),
            Escape::Digit => ClassAtom::Item(ClassItem::Digit),
            Escape::NotDigit => ClassAtom::Item(ClassItem::NotDigit),
            Escape::Space => ClassAtom::Item(ClassItem::Space),
            Escape::NotSpace => ClassAtom::Item(ClassItem::NotSpace),
            Escape::Word => ClassAtom::Item(ClassItem::Word),
            Escape::NotWord => ClassAtom::Item(ClassItem::NotWord),
            Escape::WordBoundary => ClassAtom::Rune(0x08),
            Escape::NotWordBoundary => {
                if self.flags.unicode {
                    return Err(self.err("invalid class escape"));
                }
                ClassAtom::Rune(u32::from(b'B'))
            }
            Escape::Backref(_) => return Err(self.err("invalid class escape")),
        })
    }

    fn parse_class_atom(&mut self) -> Result<ClassAtom, Error> {
        if self.peek() == Some(b'\\') {
            self.i += 1;
            self.parse_class_escape()
        } else {
            Ok(ClassAtom::Rune(self.next_rune()))
        }
    }

    pub(super) fn parse_class(&mut self) -> Result<usize, Error> {
        let neg = if self.peek() == Some(b'^') {
            self.i += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        loop {
            if self.at_end() {
                return Err(self.err("unterminated character class"));
            }
            if self.peek() == Some(b']') {
                self.i += 1;
                break;
            }
            let a = self.parse_class_atom()?;
            let range_next = self.i + 1 < self.src.len()
                && self.src.get(self.i) == Some(&b'-')
                && self.src.get(self.i + 1) != Some(&b']');
            if let ClassAtom::Rune(ar) = a {
                if range_next {
                    self.i += 1;
                    if self.at_end() {
                        if self.flags.unicode {
                            return Err(self.err("unterminated character class"));
                        }
                        items.push(ClassItem::Range(ar, ar));
                        items.push(ClassItem::Range(u32::from(b'-'), u32::from(b'-')));
                        continue;
                    }
                    let b = self.parse_class_atom()?;
                    if self.flags.unicode && !matches!(b, ClassAtom::Rune(_)) {
                        return Err(self.err("invalid character class range"));
                    }
                    match b {
                        ClassAtom::Rune(br) => {
                            if ar > br {
                                return Err(self.err("range out of order in character class"));
                            }
                            items.push(ClassItem::Range(ar, br));
                        }
                        ClassAtom::Item(item) => {
                            items.push(ClassItem::Range(ar, ar));
                            items.push(ClassItem::Range(u32::from(b'-'), u32::from(b'-')));
                            items.push(item);
                        }
                    }
                } else {
                    items.push(ClassItem::Range(ar, ar));
                }
            } else {
                let next_range = self.i + 1 < self.src.len()
                    && self.src.get(self.i) == Some(&b'-')
                    && self.src.get(self.i + 1) != Some(&b']');
                if self.flags.unicode && next_range {
                    return Err(self.err("invalid character class"));
                }
                match a {
                    ClassAtom::Item(item) => items.push(item),
                    ClassAtom::Rune(r) => items.push(ClassItem::Range(r, r)),
                }
            }
        }
        let id = self.classes.len();
        self.classes.push(Class { neg, items });
        Ok(id)
    }
}
