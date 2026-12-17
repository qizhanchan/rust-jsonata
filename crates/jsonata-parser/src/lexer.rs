//! JSONata tokenizer operating on UTF-16 code units.

use jsonata_value::{Store, Val, parse_number};

use crate::ast::{RegexFlags, TemplateOpen, ValueLit};
use crate::error::{Error, ErrorCode, ErrorValue};
use crate::text::{TextPool, TextRef, push_units_wtf8, source_to_units, unit_to_wtf8};

/// Operators and keyword operators recognized by the tokenizer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Op {
    Dot,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Comma,
    At,
    Hash,
    Semi,
    Colon,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Pipe,
    Eq,
    Lt,
    Gt,
    Caret,
    StarStar,
    DotDot,
    ColonEq,
    NotEq,
    LtEq,
    GtEq,
    TildeGt,
    QuestionColon,
    QuestionQuestion,
    And,
    Or,
    In,
    Amp,
    Bang,
    Tilde,
}

impl Op {
    pub(crate) const fn bytes(self) -> &'static [u8] {
        match self {
            Op::Dot => b".",
            Op::LBracket => b"[",
            Op::RBracket => b"]",
            Op::LBrace => b"{",
            Op::RBrace => b"}",
            Op::LParen => b"(",
            Op::RParen => b")",
            Op::Comma => b",",
            Op::At => b"@",
            Op::Hash => b"#",
            Op::Semi => b";",
            Op::Colon => b":",
            Op::Question => b"?",
            Op::Plus => b"+",
            Op::Minus => b"-",
            Op::Star => b"*",
            Op::Slash => b"/",
            Op::Percent => b"%",
            Op::Pipe => b"|",
            Op::Eq => b"=",
            Op::Lt => b"<",
            Op::Gt => b">",
            Op::Caret => b"^",
            Op::StarStar => b"**",
            Op::DotDot => b"..",
            Op::ColonEq => b":=",
            Op::NotEq => b"!=",
            Op::LtEq => b"<=",
            Op::GtEq => b">=",
            Op::TildeGt => b"~>",
            Op::QuestionColon => b"?:",
            Op::QuestionQuestion => b"??",
            Op::And => b"and",
            Op::Or => b"or",
            Op::In => b"in",
            Op::Amp => b"&",
            Op::Bang => b"!",
            Op::Tilde => b"~",
        }
    }

    fn single(c: u16) -> Option<Op> {
        let op = match char::from_u32(u32::from(c))? {
            '.' => Op::Dot,
            '[' => Op::LBracket,
            ']' => Op::RBracket,
            '{' => Op::LBrace,
            '}' => Op::RBrace,
            '(' => Op::LParen,
            ')' => Op::RParen,
            ',' => Op::Comma,
            '@' => Op::At,
            '#' => Op::Hash,
            ';' => Op::Semi,
            ':' => Op::Colon,
            '?' => Op::Question,
            '+' => Op::Plus,
            '-' => Op::Minus,
            '*' => Op::Star,
            '/' => Op::Slash,
            '%' => Op::Percent,
            '|' => Op::Pipe,
            '=' => Op::Eq,
            '<' => Op::Lt,
            '>' => Op::Gt,
            '^' => Op::Caret,
            '&' => Op::Amp,
            '!' => Op::Bang,
            '~' => Op::Tilde,
            _ => return None,
        };
        Some(op)
    }
}

pub(crate) fn is_op_char(c: u16) -> bool {
    Op::single(c).is_some()
}

pub(crate) fn is_space(c: u16) -> bool {
    matches!(c, 0x20 | 0x09 | 0x0A | 0x0D | 0x0B)
}

/// A decoded numeric literal before AST processing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NumLit {
    Int(i64),
    Num(f64),
    Big(TextRef),
}

/// Lexical token kinds.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TokKind {
    Name(TextRef),
    Variable(TextRef),
    String(TextRef),
    Number(NumLit),
    Value(ValueLit),
    Regex { pattern: TextRef, flags: RegexFlags },
    Operator(Op),
    Template(TemplateOpen),
    TemplateText(TextRef),
    TemplateEnd(TemplateOpen),
}

/// One token with its UTF-16 end position (matching the reference tokenizer).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Token {
    pub kind: TokKind,
    pub pos: u32,
}

#[derive(Clone, Copy, Debug)]
struct LexTemplate {
    kind: TemplateOpen,
    depth: i32,
}

/// Streaming tokenizer over a UTF-16 copy of the expression.
pub(crate) struct Lexer {
    units: Vec<u16>,
    pos: usize,
    templates: Vec<LexTemplate>,
}

fn pos_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Lexer {
    pub(crate) fn new(src: &[u8]) -> Self {
        Lexer {
            units: source_to_units(src),
            pos: 0,
            templates: Vec::new(),
        }
    }

    pub(crate) fn source_len(&self) -> u32 {
        pos_u32(self.units.len())
    }

    fn char_at(&self, i: usize) -> Option<u16> {
        self.units.get(i).copied()
    }

    fn scan_escape(&mut self, extra: bool) -> Result<u16, Error> {
        let Some(c) = self.char_at(self.pos) else {
            return Err(Error::at(ErrorCode::S0103, pos_u32(self.pos))
                .with_token(ErrorValue::String(Vec::new())));
        };
        let mapped = match c {
            0x22 => Some(0x22), // "
            0x5C => Some(0x5C), // backslash
            0x2F => Some(0x2F), // /
            0x62 => Some(0x08), // b
            0x66 => Some(0x0C), // f
            0x6E => Some(0x0A), // n
            0x72 => Some(0x0D), // r
            0x74 => Some(0x09), // t
            _ => None,
        };
        if let Some(u) = mapped {
            return Ok(u);
        }
        let template_extra = matches!(c, 0x7B | 0x7D | 0x3C | 0x3E | 0x00AB | 0x00BB);
        if extra && template_extra {
            return Ok(c);
        }
        if c == u16::from(b'u') {
            let h0 = self.hex_at(self.pos.saturating_add(1));
            let h1 = self.hex_at(self.pos.saturating_add(2));
            let h2 = self.hex_at(self.pos.saturating_add(3));
            let h3 = self.hex_at(self.pos.saturating_add(4));
            if let (Some(a), Some(b), Some(d), Some(e)) = (h0, h1, h2, h3) {
                let value = (a << 12) | (b << 8) | (d << 4) | e;
                self.pos = self.pos.saturating_add(4);
                return Ok(value as u16);
            }
            return Err(Error::at(ErrorCode::S0104, pos_u32(self.pos)));
        }
        let token = unit_to_wtf8(c);
        Err(Error::at(ErrorCode::S0103, pos_u32(self.pos)).with_token(ErrorValue::String(token)))
    }

    fn hex_at(&self, i: usize) -> Option<u32> {
        let c = self.char_at(i)?;
        let ch = char::from_u32(u32::from(c))?;
        ch.to_digit(16)
    }

    fn is_template_close(&self, kind: TemplateOpen) -> bool {
        match kind {
            TemplateOpen::Guillemet => self.char_at(self.pos) == Some(0x00BB),
            TemplateOpen::Angle => {
                self.char_at(self.pos) == Some(u16::from(b'>'))
                    && self.char_at(self.pos.saturating_add(1)) == Some(u16::from(b'>'))
            }
        }
    }

    fn next_template_token(&mut self, text: &mut TextPool) -> Result<Option<Token>, Error> {
        let Some(&tm) = self.templates.last() else {
            return Ok(None);
        };
        if self.pos >= self.units.len() {
            return Ok(None);
        }
        if self.is_template_close(tm.kind) {
            self.pos = self.pos.saturating_add(tm.kind.close_len());
            self.templates.pop();
            return Ok(Some(Token {
                kind: TokKind::TemplateEnd(tm.kind),
                pos: pos_u32(self.pos),
            }));
        }
        let mut units: Vec<u16> = Vec::new();
        while self.pos < self.units.len() {
            let Some(c) = self.char_at(self.pos) else {
                break;
            };
            if c == u16::from(b'{') || self.is_template_close(tm.kind) {
                break;
            }
            if c == u16::from(b'\\') {
                self.pos = self.pos.saturating_add(1);
                let u = self.scan_escape(true)?;
                units.push(u);
            } else if c == u16::from(b'}') {
                return Err(
                    Error::at(ErrorCode::S0108, pos_u32(self.pos.saturating_add(1)))
                        .with_token(ErrorValue::from_bytes(b"}")),
                );
            } else {
                units.push(c);
            }
            self.pos = self.pos.saturating_add(1);
        }
        let handle = text.add_units(&units);
        Ok(Some(Token {
            kind: TokKind::TemplateText(handle),
            pos: pos_u32(self.pos),
        }))
    }

    fn scan_regex(
        &mut self,
        start: usize,
        text: &mut TextPool,
    ) -> Result<(TextRef, RegexFlags), Error> {
        let mut depth: i64 = 0;
        while self.pos < self.units.len() {
            let c = self.char_at(self.pos).unwrap_or(0);
            if c == u16::from(b'/') && depth == 0 {
                let mut backslashes = 0usize;
                let mut j = self.pos;
                while j > 0 && self.char_at(j - 1) == Some(u16::from(b'\\')) {
                    backslashes += 1;
                    j -= 1;
                }
                if backslashes.is_multiple_of(2) {
                    if self.pos == start {
                        return Err(Error::at(ErrorCode::S0301, pos_u32(self.pos)));
                    }
                    let slice = self.units.get(start..self.pos).unwrap_or(&[]);
                    let pattern = text.add_units(slice);
                    self.pos = self.pos.saturating_add(1);
                    let mut flags = RegexFlags::GLOBAL;
                    while let Some(f) = self.char_at(self.pos) {
                        if f == u16::from(b'i') {
                            flags |= RegexFlags::IGNORE_CASE;
                            self.pos = self.pos.saturating_add(1);
                        } else if f == u16::from(b'm') {
                            flags |= RegexFlags::MULTILINE;
                            self.pos = self.pos.saturating_add(1);
                        } else {
                            break;
                        }
                    }
                    return Ok((pattern, flags));
                }
            }
            let prev_backslash =
                self.pos > 0 && self.char_at(self.pos - 1) == Some(u16::from(b'\\'));
            if matches!(c, 0x28 | 0x5B | 0x7B) && !prev_backslash {
                depth = depth.saturating_add(1);
            }
            if matches!(c, 0x29 | 0x5D | 0x7D) && !prev_backslash {
                depth = depth.saturating_sub(1);
            }
            self.pos = self.pos.saturating_add(1);
        }
        Err(Error::at(ErrorCode::S0302, pos_u32(self.pos)))
    }

    fn match_number(&self, start: usize) -> Option<usize> {
        let mut i = start;
        if self.char_at(i) == Some(u16::from(b'-')) {
            i += 1;
        }
        match self.char_at(i) {
            Some(c) if c == u16::from(b'0') => i += 1,
            Some(c) if (u16::from(b'1')..=u16::from(b'9')).contains(&c) => {
                i += 1;
                while self
                    .char_at(i)
                    .is_some_and(|d| (u16::from(b'0')..=u16::from(b'9')).contains(&d))
                {
                    i += 1;
                }
            }
            _ => return None,
        }
        if self.char_at(i) == Some(u16::from(b'.'))
            && self
                .char_at(i.saturating_add(1))
                .is_some_and(|d| (u16::from(b'0')..=u16::from(b'9')).contains(&d))
        {
            i += 2;
            while self
                .char_at(i)
                .is_some_and(|d| (u16::from(b'0')..=u16::from(b'9')).contains(&d))
            {
                i += 1;
            }
        }
        if matches!(
            self.char_at(i),
            Some(c) if c == u16::from(b'e') || c == u16::from(b'E')
        ) {
            let mut j = i.saturating_add(1);
            if matches!(
                self.char_at(j),
                Some(c) if c == u16::from(b'+') || c == u16::from(b'-')
            ) {
                j += 1;
            }
            if self
                .char_at(j)
                .is_some_and(|d| (u16::from(b'0')..=u16::from(b'9')).contains(&d))
            {
                j += 1;
                while self
                    .char_at(j)
                    .is_some_and(|d| (u16::from(b'0')..=u16::from(b'9')).contains(&d))
                {
                    j += 1;
                }
                i = j;
            }
        }
        Some(i)
    }

    /// Reads the next token. `infix` true means the token follows a complete
    /// operand, where `/` is division and `<<` is not a template.
    pub(crate) fn next(
        &mut self,
        infix: bool,
        text: &mut TextPool,
        scratch: &mut Store,
    ) -> Result<Option<Token>, Error> {
        loop {
            if let Some(tm) = self.templates.last().copied()
                && tm.depth == 0
                && self.char_at(self.pos) != Some(u16::from(b'{'))
            {
                return self.next_template_token(text);
            }
            if self.pos >= self.units.len() {
                return Ok(None);
            }
            while self.char_at(self.pos).is_some_and(is_space) {
                self.pos = self.pos.saturating_add(1);
            }
            if self.pos >= self.units.len() {
                return Ok(None);
            }
            let c = self.char_at(self.pos).unwrap_or(0);
            let next_c = self.char_at(self.pos.saturating_add(1));
            if c == u16::from(b'/') && next_c == Some(u16::from(b'*')) {
                let comment_start = self.pos;
                self.pos = self.pos.saturating_add(2);
                let mut current = self.char_at(self.pos);
                while !(current == Some(u16::from(b'*'))
                    && self.char_at(self.pos.saturating_add(1)) == Some(u16::from(b'/')))
                {
                    self.pos = self.pos.saturating_add(1);
                    if self.pos >= self.units.len() {
                        return Err(Error::at(ErrorCode::S0106, pos_u32(comment_start)));
                    }
                    current = self.char_at(self.pos);
                }
                self.pos = self.pos.saturating_add(2);
                continue;
            }
            if !infix && c == u16::from(b'/') {
                self.pos = self.pos.saturating_add(1);
                let start = self.pos;
                let (pattern, flags) = self.scan_regex(start, text)?;
                return Ok(Some(Token {
                    kind: TokKind::Regex { pattern, flags },
                    pos: pos_u32(self.pos),
                }));
            }
            if c == 0x00AB || (!infix && c == u16::from(b'<') && next_c == Some(u16::from(b'<'))) {
                let open = if c == 0x00AB {
                    TemplateOpen::Guillemet
                } else {
                    TemplateOpen::Angle
                };
                self.pos = self.pos.saturating_add(open.open_len());
                self.templates.push(LexTemplate {
                    kind: open,
                    depth: 0,
                });
                return Ok(Some(Token {
                    kind: TokKind::Template(open),
                    pos: pos_u32(self.pos),
                }));
            }
            let two = |a: u8, b: u8| c == u16::from(a) && next_c == Some(u16::from(b));
            let double = if two(b'.', b'.') {
                Some(Op::DotDot)
            } else if two(b':', b'=') {
                Some(Op::ColonEq)
            } else if two(b'!', b'=') {
                Some(Op::NotEq)
            } else if two(b'>', b'=') {
                Some(Op::GtEq)
            } else if two(b'<', b'=') {
                Some(Op::LtEq)
            } else if two(b'*', b'*') {
                Some(Op::StarStar)
            } else if two(b'~', b'>') {
                Some(Op::TildeGt)
            } else if two(b'?', b':') {
                Some(Op::QuestionColon)
            } else if two(b'?', b'?') {
                Some(Op::QuestionQuestion)
            } else {
                None
            };
            if let Some(op) = double {
                self.pos = self.pos.saturating_add(2);
                return Ok(Some(Token {
                    kind: TokKind::Operator(op),
                    pos: pos_u32(self.pos),
                }));
            }
            if let Some(op) = Op::single(c) {
                self.pos = self.pos.saturating_add(1);
                if let Some(tm) = self.templates.last_mut() {
                    if c == u16::from(b'{') {
                        tm.depth = tm.depth.saturating_add(1);
                    } else if c == u16::from(b'}') {
                        tm.depth = tm.depth.saturating_sub(1);
                    }
                }
                return Ok(Some(Token {
                    kind: TokKind::Operator(op),
                    pos: pos_u32(self.pos),
                }));
            }
            if c == u16::from(b'"') || c == u16::from(b'\'') {
                let quote = c;
                self.pos = self.pos.saturating_add(1);
                let mut units: Vec<u16> = Vec::new();
                while self.pos < self.units.len() {
                    let cc = self.char_at(self.pos).unwrap_or(0);
                    if cc == u16::from(b'\\') {
                        self.pos = self.pos.saturating_add(1);
                        let u = self.scan_escape(false)?;
                        units.push(u);
                    } else if cc == quote {
                        self.pos = self.pos.saturating_add(1);
                        let handle = text.add_units(&units);
                        return Ok(Some(Token {
                            kind: TokKind::String(handle),
                            pos: pos_u32(self.pos),
                        }));
                    } else {
                        units.push(cc);
                    }
                    self.pos = self.pos.saturating_add(1);
                }
                return Err(Error::at(ErrorCode::S0101, pos_u32(self.pos)));
            }
            if let Some(num_end) = self.match_number(self.pos) {
                let start = self.pos;
                let mut ascii: Vec<u8> = Vec::with_capacity(num_end.saturating_sub(start));
                for &u in self.units.get(start..num_end).unwrap_or(&[]) {
                    ascii.push(u as u8);
                }
                scratch.reset();
                let parsed = parse_number(scratch, &ascii);
                let num = match parsed {
                    Ok(Val::Int(n)) => Some(NumLit::Int(n)),
                    Ok(Val::Num(f)) => Some(NumLit::Num(f)),
                    Ok(Val::Big(handle)) => {
                        let bytes = scratch.bytes(handle);
                        let r = text.add(bytes);
                        Some(NumLit::Big(r))
                    }
                    Ok(_) => None,
                    Err(err) => {
                        if err.code.as_str() == "U1002" {
                            return Err(Error::new(ErrorCode::U1002, Some(pos_u32(start))));
                        }
                        None
                    }
                };
                let finite = match num {
                    Some(NumLit::Int(n)) => (n as f64).is_finite(),
                    Some(NumLit::Num(f)) => f.is_finite(),
                    Some(NumLit::Big(r)) => {
                        let bytes = text.get(r);
                        std::str::from_utf8(bytes)
                            .ok()
                            .and_then(|s| s.parse::<f64>().ok())
                            .is_some_and(f64::is_finite)
                    }
                    None => false,
                };
                if let (Some(lit), true) = (num, finite) {
                    self.pos = num_end;
                    return Ok(Some(Token {
                        kind: TokKind::Number(lit),
                        pos: pos_u32(self.pos),
                    }));
                }
                return Err(Error::at(ErrorCode::S0102, pos_u32(start))
                    .with_token(ErrorValue::String(ascii)));
            }
            if c == u16::from(b'`') {
                self.pos = self.pos.saturating_add(1);
                let start = self.pos;
                let mut end = None;
                for i in start..self.units.len() {
                    if self.char_at(i) == Some(u16::from(b'`')) {
                        end = Some(i);
                        break;
                    }
                }
                if let Some(end) = end {
                    let bytes = {
                        let mut b = Vec::new();
                        push_units_wtf8(self.units.get(start..end).unwrap_or(&[]), &mut b);
                        b
                    };
                    let handle = text.add(&bytes);
                    self.pos = end.saturating_add(1);
                    return Ok(Some(Token {
                        kind: TokKind::Name(handle),
                        pos: pos_u32(self.pos),
                    }));
                }
                self.pos = self.units.len();
                return Err(Error::at(ErrorCode::S0105, pos_u32(self.pos)));
            }
            // Name, variable or keyword.
            let mut i = self.pos;
            while let Some(ch) = self.char_at(i) {
                if is_space(ch) || is_op_char(ch) {
                    break;
                }
                i = i.saturating_add(1);
            }
            let slice = self.units.get(self.pos..i).unwrap_or(&[]);
            let start = self.pos;
            self.pos = i;
            if c == u16::from(b'$') {
                let name_units = self.units.get(start.saturating_add(1)..i).unwrap_or(&[]);
                let mut bytes = Vec::new();
                push_units_wtf8(name_units, &mut bytes);
                let handle = text.add(&bytes);
                return Ok(Some(Token {
                    kind: TokKind::Variable(handle),
                    pos: pos_u32(i),
                }));
            }
            let mut name_bytes = Vec::new();
            push_units_wtf8(slice, &mut name_bytes);
            let keyword = match name_bytes.as_slice() {
                b"or" => Some(Ok(Op::Or)),
                b"in" => Some(Ok(Op::In)),
                b"and" => Some(Ok(Op::And)),
                b"true" => Some(Err(ValueLit::Bool(true))),
                b"false" => Some(Err(ValueLit::Bool(false))),
                b"null" => Some(Err(ValueLit::Null)),
                _ => None,
            };
            return match keyword {
                Some(Ok(op)) => Ok(Some(Token {
                    kind: TokKind::Operator(op),
                    pos: pos_u32(i),
                })),
                Some(Err(v)) => Ok(Some(Token {
                    kind: TokKind::Value(v),
                    pos: pos_u32(i),
                })),
                None => {
                    if name_bytes.is_empty() && i == self.units.len() {
                        return Ok(None);
                    }
                    let handle = text.add(&name_bytes);
                    Ok(Some(Token {
                        kind: TokKind::Name(handle),
                        pos: pos_u32(i),
                    }))
                }
            };
        }
    }
}
