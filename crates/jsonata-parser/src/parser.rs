//! Top-down operator-precedence parser building the raw AST.

use jsonata_value::Store;

use crate::ast::{BinaryOp, NodeId, ValueLit};
use crate::error::{Error, ErrorCode, ErrorValue};
use crate::lexer::{Lexer, NumLit, Op, TokKind, Token};
use crate::raw::{RawArena, RawBinaryOp, RawKind};
use crate::signature::Signature;
use crate::text::TextPool;

/// Maximum syntactic expression nesting depth.
pub(crate) const MAX_EXPR_DEPTH: u32 = 1000;

/// Symbol identifiers corresponding to the reference parser's symbol table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sym {
    End,
    Name,
    Literal,
    Regex,
    Template,
    TemplateText,
    TemplateEnd,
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
}

impl Sym {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Sym::End => "(end)",
            Sym::Name => "(name)",
            Sym::Literal => "(literal)",
            Sym::Regex => "(regex)",
            Sym::Template => "(template)",
            Sym::TemplateText => "(template-text)",
            Sym::TemplateEnd => "(template-end)",
            Sym::Dot => ".",
            Sym::LBracket => "[",
            Sym::RBracket => "]",
            Sym::LBrace => "{",
            Sym::RBrace => "}",
            Sym::LParen => "(",
            Sym::RParen => ")",
            Sym::Comma => ",",
            Sym::At => "@",
            Sym::Hash => "#",
            Sym::Semi => ";",
            Sym::Colon => ":",
            Sym::Question => "?",
            Sym::Plus => "+",
            Sym::Minus => "-",
            Sym::Star => "*",
            Sym::Slash => "/",
            Sym::Percent => "%",
            Sym::Pipe => "|",
            Sym::Eq => "=",
            Sym::Lt => "<",
            Sym::Gt => ">",
            Sym::Caret => "^",
            Sym::StarStar => "**",
            Sym::DotDot => "..",
            Sym::ColonEq => ":=",
            Sym::NotEq => "!=",
            Sym::LtEq => "<=",
            Sym::GtEq => ">=",
            Sym::TildeGt => "~>",
            Sym::QuestionColon => "?:",
            Sym::QuestionQuestion => "??",
            Sym::And => "and",
            Sym::Or => "or",
            Sym::In => "in",
            Sym::Amp => "&",
        }
    }

    pub(crate) const fn lbp(self) -> u8 {
        match self {
            Sym::Dot => 75,
            Sym::LBracket | Sym::LParen | Sym::At | Sym::Hash => 80,
            Sym::LBrace => 70,
            Sym::Plus | Sym::Minus | Sym::Amp => 50,
            Sym::Star | Sym::Slash | Sym::Percent => 60,
            Sym::Eq
            | Sym::Lt
            | Sym::Gt
            | Sym::NotEq
            | Sym::LtEq
            | Sym::GtEq
            | Sym::TildeGt
            | Sym::In
            | Sym::QuestionColon
            | Sym::QuestionQuestion
            | Sym::Caret => 40,
            Sym::And => 30,
            Sym::Or => 25,
            Sym::Question => 20,
            Sym::ColonEq => 10,
            _ => 0,
        }
    }
}

fn op_sym(op: Op) -> Option<Sym> {
    Some(match op {
        Op::Dot => Sym::Dot,
        Op::LBracket => Sym::LBracket,
        Op::RBracket => Sym::RBracket,
        Op::LBrace => Sym::LBrace,
        Op::RBrace => Sym::RBrace,
        Op::LParen => Sym::LParen,
        Op::RParen => Sym::RParen,
        Op::Comma => Sym::Comma,
        Op::At => Sym::At,
        Op::Hash => Sym::Hash,
        Op::Semi => Sym::Semi,
        Op::Colon => Sym::Colon,
        Op::Question => Sym::Question,
        Op::Plus => Sym::Plus,
        Op::Minus => Sym::Minus,
        Op::Star => Sym::Star,
        Op::Slash => Sym::Slash,
        Op::Percent => Sym::Percent,
        Op::Pipe => Sym::Pipe,
        Op::Eq => Sym::Eq,
        Op::Lt => Sym::Lt,
        Op::Gt => Sym::Gt,
        Op::Caret => Sym::Caret,
        Op::StarStar => Sym::StarStar,
        Op::DotDot => Sym::DotDot,
        Op::ColonEq => Sym::ColonEq,
        Op::NotEq => Sym::NotEq,
        Op::LtEq => Sym::LtEq,
        Op::GtEq => Sym::GtEq,
        Op::TildeGt => Sym::TildeGt,
        Op::QuestionColon => Sym::QuestionColon,
        Op::QuestionQuestion => Sym::QuestionQuestion,
        Op::And => Sym::And,
        Op::Or => Sym::Or,
        Op::In => Sym::In,
        Op::Amp => Sym::Amp,
        Op::Bang | Op::Tilde => return None,
    })
}

fn is_starts_operand(sym: Sym) -> bool {
    matches!(
        sym,
        Sym::Minus | Sym::LParen | Sym::LBracket | Sym::LBrace | Sym::Pipe
    )
}

/// Output of parsing before AST post-processing.
pub(crate) struct Parsed {
    pub raw: RawArena,
    pub root: NodeId,
    pub text: TextPool,
    pub signatures: Vec<Signature>,
}

/// Pratt parser state.
pub(crate) struct Parser {
    pub(crate) lexer: Lexer,
    pub(crate) raw: RawArena,
    pub(crate) text: TextPool,
    pub(crate) scratch: Store,
    pub(crate) signatures: Vec<Signature>,
    pub(crate) cur_sym: Sym,
    pub(crate) cur_node: NodeId,
    pub(crate) depth: u32,
}

impl Parser {
    pub(crate) fn new(src: &[u8]) -> Self {
        Parser {
            lexer: Lexer::new(src),
            raw: RawArena::new(),
            text: TextPool::new(),
            scratch: Store::new(0),
            signatures: Vec::new(),
            cur_sym: Sym::End,
            cur_node: NodeId(0),
            depth: 0,
        }
    }

    pub(crate) fn raw_value(&self, id: NodeId) -> Option<ErrorValue> {
        let node = self.raw.node(id);
        match node.kind {
            RawKind::End => Some(ErrorValue::from_bytes(b"(end)")),
            RawKind::Name(t)
            | RawKind::Variable(t)
            | RawKind::String(t)
            | RawKind::TemplateText(t) => Some(ErrorValue::from_bytes(self.text.get(t))),
            RawKind::Number(n) => {
                let f = match n {
                    NumLit::Int(v) => v as f64,
                    NumLit::Num(v) => v,
                    NumLit::Big(r) => std::str::from_utf8(self.text.get(r))
                        .ok()
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(f64::NAN),
                };
                Some(ErrorValue::Number(f))
            }
            RawKind::Value(ValueLit::Bool(b)) => Some(ErrorValue::Bool(b)),
            RawKind::Value(ValueLit::Null) => Some(ErrorValue::Null),
            RawKind::Regex { .. } => Some(ErrorValue::Regex),
            RawKind::Operator(op) => Some(ErrorValue::from_bytes(op.bytes())),
            RawKind::Wildcard => Some(ErrorValue::from_bytes(b"*")),
            RawKind::Descendant => Some(ErrorValue::from_bytes(b"**")),
            RawKind::Parent => Some(ErrorValue::from_bytes(b"%")),
            RawKind::TemplateStart(open) | RawKind::Template { open, .. } => {
                Some(ErrorValue::from_bytes(open.open_bytes()))
            }
            RawKind::TemplateEnd(open) => Some(ErrorValue::from_bytes(open.close_bytes())),
            RawKind::Binary { op, .. } => {
                let bytes: &[u8] = match op {
                    RawBinaryOp::Dot => b".",
                    RawBinaryOp::Filter => b"[",
                    RawBinaryOp::Bind => b":=",
                    RawBinaryOp::Focus => b"@",
                    RawBinaryOp::Index => b"#",
                    RawBinaryOp::Apply => b"~>",
                    RawBinaryOp::Binary(b) => b.as_str().as_bytes(),
                };
                Some(ErrorValue::from_bytes(bytes))
            }
            RawKind::Object { .. } => Some(ErrorValue::from_bytes(b"{")),
            RawKind::Array { .. } => Some(ErrorValue::from_bytes(b"[")),
            RawKind::Block { .. }
            | RawKind::Function { .. }
            | RawKind::Partial { .. }
            | RawKind::Lambda { .. } => Some(ErrorValue::from_bytes(b"(")),
            RawKind::Condition { op, .. } => Some(ErrorValue::from_bytes(op.bytes())),
            RawKind::Transform { .. } => Some(ErrorValue::from_bytes(b"|")),
            RawKind::OrderBy { .. } => Some(ErrorValue::from_bytes(b"^")),
            RawKind::Negate { .. } => Some(ErrorValue::from_bytes(b"-")),
        }
    }

    pub(crate) fn cur_pos(&self) -> Option<u32> {
        self.raw.node(self.cur_node).pos
    }

    pub(crate) fn advance(&mut self, expect: Option<Sym>, infix: bool) -> Result<(), Error> {
        if let Some(expected) = expect
            && self.cur_sym != expected
        {
            let code = if self.cur_sym == Sym::End {
                ErrorCode::S0203
            } else {
                ErrorCode::S0202
            };
            let pos = self.cur_pos();
            let mut err = Error::new(code, pos);
            if let Some(tok) = self.raw_value(self.cur_node) {
                err = err.with_token(tok);
            }
            return Err(err.with_value(ErrorValue::from_bytes(expected.label().as_bytes())));
        }
        let tok = self.lexer.next(infix, &mut self.text, &mut self.scratch)?;
        let Some(tok) = tok else {
            let pos = Some(self.lexer.source_len());
            let id = self.raw.add_node(RawKind::End, pos);
            self.cur_sym = Sym::End;
            self.cur_node = id;
            return Ok(());
        };
        self.install_token(tok)
    }

    pub(crate) fn install_token(&mut self, tok: Token) -> Result<(), Error> {
        let (sym, kind) = match tok.kind {
            TokKind::Name(t) => (Sym::Name, RawKind::Name(t)),
            TokKind::Variable(t) => (Sym::Name, RawKind::Variable(t)),
            TokKind::String(t) => (Sym::Literal, RawKind::String(t)),
            TokKind::Number(n) => (Sym::Literal, RawKind::Number(n)),
            TokKind::Value(v) => (Sym::Literal, RawKind::Value(v)),
            TokKind::Regex { pattern, flags } => (Sym::Regex, RawKind::Regex { pattern, flags }),
            TokKind::Operator(op) => match op_sym(op) {
                Some(sym) => (sym, RawKind::Operator(op)),
                None => {
                    return Err(Error::at(ErrorCode::S0204, tok.pos)
                        .with_token(ErrorValue::from_bytes(op.bytes())));
                }
            },
            TokKind::Template(open) => (Sym::Template, RawKind::TemplateStart(open)),
            TokKind::TemplateText(t) => (Sym::TemplateText, RawKind::TemplateText(t)),
            TokKind::TemplateEnd(open) => (Sym::TemplateEnd, RawKind::TemplateEnd(open)),
        };
        let id = self.raw.add_node(kind, Some(tok.pos));
        self.cur_sym = sym;
        self.cur_node = id;
        Ok(())
    }

    pub(crate) fn expression(&mut self, rbp: u8) -> Result<NodeId, Error> {
        stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
            if self.depth >= MAX_EXPR_DEPTH {
                let pos = self.cur_pos();
                return Err(Error::new(ErrorCode::U1003, pos));
            }
            self.depth = self.depth.saturating_add(1);
            let res = self.expression_inner(rbp);
            self.depth = self.depth.saturating_sub(1);
            res
        })
    }

    pub(crate) fn expression_inner(&mut self, rbp: u8) -> Result<NodeId, Error> {
        let t_node = self.cur_node;
        let t_sym = self.cur_sym;
        let starts =
            is_starts_operand(t_sym) && matches!(self.raw.node(t_node).kind, RawKind::Operator(_));
        self.advance(None, !starts)?;
        let mut left = self.nud(t_sym, t_node)?;
        while rbp < self.cur_sym.lbp() {
            let op_node = self.cur_node;
            let op_sym = self.cur_sym;
            self.advance(None, false)?;
            left = self.led(op_sym, op_node, left)?;
        }
        Ok(left)
    }

    pub(crate) fn base_nud_error(&self, node: NodeId) -> Error {
        let n = self.raw.node(node);
        let mut err = Error::new(ErrorCode::S0211, n.pos);
        if let Some(tok) = self.raw_value(node) {
            err = err.with_token(tok);
        }
        err
    }

    pub(crate) fn base_led_error(&self, node: NodeId) -> Error {
        self.base_nud_error(node)
    }

    pub(crate) fn nud(&mut self, sym: Sym, node: NodeId) -> Result<NodeId, Error> {
        match sym {
            Sym::Name | Sym::Literal | Sym::Regex | Sym::End | Sym::And | Sym::Or | Sym::In => {
                Ok(node)
            }
            Sym::Minus => {
                let expr = self.expression(70)?;
                self.raw.set_kind(node, RawKind::Negate { expr });
                Ok(node)
            }
            Sym::LParen => self.parse_block(node),
            Sym::LBracket => self.parse_array(node),
            Sym::LBrace => self.parse_object(node, None),
            Sym::Pipe => self.parse_transform(node),
            Sym::Star => {
                self.raw.set_kind(node, RawKind::Wildcard);
                Ok(node)
            }
            Sym::StarStar => {
                self.raw.set_kind(node, RawKind::Descendant);
                Ok(node)
            }
            Sym::Percent => {
                self.raw.set_kind(node, RawKind::Parent);
                Ok(node)
            }
            Sym::Template => self.parse_template(node),
            _ => Err(self.base_nud_error(node)),
        }
    }

    pub(crate) fn led(&mut self, sym: Sym, node: NodeId, left: NodeId) -> Result<NodeId, Error> {
        match sym {
            Sym::Dot => self.binary(node, left, RawBinaryOp::Dot, 75),
            Sym::Plus => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Add), 50),
            Sym::Minus => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Sub), 50),
            Sym::Star => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Mul), 60),
            Sym::Slash => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Div), 60),
            Sym::Percent => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Mod), 60),
            Sym::Eq => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Eq), 40),
            Sym::NotEq => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Ne), 40),
            Sym::Lt => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Lt), 40),
            Sym::LtEq => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Le), 40),
            Sym::Gt => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Gt), 40),
            Sym::GtEq => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Ge), 40),
            Sym::Amp => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Concat), 50),
            Sym::And => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::And), 30),
            Sym::Or => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::Or), 25),
            Sym::In => self.binary(node, left, RawBinaryOp::Binary(BinaryOp::In), 40),
            Sym::TildeGt => self.binary(node, left, RawBinaryOp::Apply, 40),
            Sym::QuestionColon => self.parse_elvis(node, left),
            Sym::QuestionQuestion => self.parse_coalesce(node, left),
            Sym::LParen => self.parse_call(node, left),
            Sym::LBracket => self.parse_filter(node, left),
            Sym::LBrace => self.parse_object(node, Some(left)),
            Sym::Caret => self.parse_order_by(node, left),
            Sym::ColonEq => self.parse_bind(node, left),
            Sym::At => self.parse_bind_var(node, left, RawBinaryOp::Focus, Sym::At),
            Sym::Hash => self.parse_bind_var(node, left, RawBinaryOp::Index, Sym::Hash),
            Sym::Question => self.parse_ternary(node, left),
            _ => Err(self.base_led_error(node)),
        }
    }

    pub(crate) fn binary(
        &mut self,
        node: NodeId,
        left: NodeId,
        op: RawBinaryOp,
        bp: u8,
    ) -> Result<NodeId, Error> {
        let rhs = self.expression(bp)?;
        self.raw
            .set_kind(node, RawKind::Binary { op, lhs: left, rhs });
        Ok(node)
    }

    /// Runs the tokenizer and Pratt parser and returns the raw AST.
    pub(crate) fn parse(mut self) -> Result<Parsed, Error> {
        self.advance(None, false)?;
        let root = self.expression(0)?;
        if self.cur_sym != Sym::End {
            let pos = self.cur_pos();
            let mut err = Error::new(ErrorCode::S0201, pos);
            if let Some(tok) = self.raw_value(self.cur_node) {
                err = err.with_token(tok);
            }
            return Err(err);
        }
        Ok(Parsed {
            raw: self.raw,
            root,
            text: self.text,
            signatures: self.signatures,
        })
    }
}
