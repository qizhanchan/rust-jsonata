//! Parser sub-methods for individual grammar constructs.

use jsonata_value::{Store, append_number};

use crate::ast::{
    BinaryOp, NO_SIGNATURE, NodeId, Pair, Part, SignatureId, TemplateOpen, Term, ValueLit,
};
use crate::error::{Error, ErrorCode, ErrorValue};
use crate::lexer::{NumLit, Op};
use crate::parser::{Parser, Sym};
use crate::raw::{ConditionOp, RawBinaryOp, RawKind};
use crate::signature::{SignatureErrorCode, parse_signature};

impl Parser {
    pub(crate) fn parse_block(&mut self, node: NodeId) -> Result<NodeId, Error> {
        let mut exprs = Vec::new();
        while self.cur_sym != Sym::RParen {
            let e = self.expression(0)?;
            exprs.push(e);
            if self.cur_sym != Sym::Semi {
                break;
            }
            self.advance(Some(Sym::Semi), false)?;
        }
        self.advance(Some(Sym::RParen), true)?;
        let list = self.raw.add_node_list(exprs);
        self.raw
            .set_kind(node, RawKind::Block { expressions: list });
        Ok(node)
    }

    pub(crate) fn parse_array(&mut self, node: NodeId) -> Result<NodeId, Error> {
        let mut items = Vec::new();
        if self.cur_sym != Sym::RBracket {
            loop {
                let mut item = self.expression(0)?;
                if self.cur_sym == Sym::DotDot {
                    let dot_pos = self.cur_pos();
                    self.advance(Some(Sym::DotDot), false)?;
                    let rhs = self.expression(0)?;
                    item = self.raw.add_node(
                        RawKind::Binary {
                            op: RawBinaryOp::Binary(BinaryOp::Range),
                            lhs: item,
                            rhs,
                        },
                        dot_pos,
                    );
                }
                items.push(item);
                if self.cur_sym != Sym::Comma {
                    break;
                }
                self.advance(Some(Sym::Comma), false)?;
            }
        }
        self.advance(Some(Sym::RBracket), true)?;
        let list = self.raw.add_node_list(items);
        self.raw.set_kind(node, RawKind::Array { items: list });
        Ok(node)
    }

    pub(crate) fn parse_object(
        &mut self,
        node: NodeId,
        left: Option<NodeId>,
    ) -> Result<NodeId, Error> {
        let mut pairs = Vec::new();
        if self.cur_sym != Sym::RBrace {
            loop {
                let key = self.expression(0)?;
                self.advance(Some(Sym::Colon), false)?;
                let value = self.expression(0)?;
                pairs.push(Pair { key, value });
                if self.cur_sym != Sym::Comma {
                    break;
                }
                self.advance(Some(Sym::Comma), false)?;
            }
        }
        self.advance(Some(Sym::RBrace), true)?;
        let list = self.raw.add_pair_list(pairs);
        self.raw.set_kind(
            node,
            RawKind::Object {
                lhs: left,
                pairs: list,
            },
        );
        Ok(node)
    }

    pub(crate) fn parse_transform(&mut self, node: NodeId) -> Result<NodeId, Error> {
        let pattern = self.expression(0)?;
        self.advance(Some(Sym::Pipe), false)?;
        let update = self.expression(0)?;
        let mut delete = None;
        if self.cur_sym == Sym::Comma {
            self.advance(Some(Sym::Comma), false)?;
            delete = Some(self.expression(0)?);
        }
        self.advance(Some(Sym::Pipe), false)?;
        self.raw.set_kind(
            node,
            RawKind::Transform {
                pattern,
                update,
                delete,
            },
        );
        Ok(node)
    }

    pub(crate) fn parse_template(&mut self, node: NodeId) -> Result<NodeId, Error> {
        let open = match self.raw.node(node).kind {
            RawKind::TemplateStart(open) => open,
            _ => TemplateOpen::Guillemet,
        };
        let mut parts: Vec<Part> = Vec::new();
        loop {
            match self.cur_sym {
                Sym::TemplateText => {
                    if let RawKind::TemplateText(t) = self.raw.node(self.cur_node).kind {
                        parts.push(Part::Text(t));
                    }
                    self.advance(None, false)?;
                }
                Sym::LBrace => {
                    let brace_pos = self.cur_pos();
                    self.advance(None, false)?;
                    if self.cur_sym != Sym::RBrace {
                        let expression = self.expression(0)?;
                        parts.push(Part::Expression {
                            expression,
                            position: brace_pos,
                        });
                    }
                    self.advance(Some(Sym::RBrace), false)?;
                }
                Sym::TemplateEnd => {
                    self.advance(None, true)?;
                    let list = self.raw.add_part_list(parts);
                    self.raw
                        .set_kind(node, RawKind::Template { open, parts: list });
                    return Ok(node);
                }
                Sym::End => {
                    let pos = self.cur_pos();
                    let mut err = Error::new(ErrorCode::S0107, pos);
                    err = err.with_value(ErrorValue::from_bytes(open.close_bytes()));
                    return Err(err);
                }
                _ => {
                    let list = self.raw.add_part_list(parts);
                    self.raw
                        .set_kind(node, RawKind::Template { open, parts: list });
                    return Ok(node);
                }
            }
        }
    }

    pub(crate) fn parse_filter(&mut self, node: NodeId, left: NodeId) -> Result<NodeId, Error> {
        if self.cur_sym == Sym::RBracket {
            let mut step = left;
            while let RawKind::Binary {
                op: RawBinaryOp::Filter,
                lhs,
                ..
            } = self.raw.node(step).kind
            {
                step = lhs;
            }
            self.raw.set_keep_array(step);
            self.advance(Some(Sym::RBracket), false)?;
            return Ok(left);
        }
        let rhs = self.expression(0)?;
        self.advance(Some(Sym::RBracket), true)?;
        self.raw.set_kind(
            node,
            RawKind::Binary {
                op: RawBinaryOp::Filter,
                lhs: left,
                rhs,
            },
        );
        Ok(node)
    }

    pub(crate) fn parse_order_by(&mut self, node: NodeId, left: NodeId) -> Result<NodeId, Error> {
        self.advance(Some(Sym::LParen), false)?;
        let mut terms = Vec::new();
        loop {
            let mut descending = false;
            if self.cur_sym == Sym::Lt {
                self.advance(Some(Sym::Lt), false)?;
            } else if self.cur_sym == Sym::Gt {
                descending = true;
                self.advance(Some(Sym::Gt), false)?;
            }
            let expression = self.expression(0)?;
            terms.push(Term {
                descending,
                expression,
            });
            if self.cur_sym != Sym::Comma {
                break;
            }
            self.advance(Some(Sym::Comma), false)?;
        }
        self.advance(Some(Sym::RParen), false)?;
        let list = self.raw.add_term_list(terms);
        self.raw.set_kind(
            node,
            RawKind::OrderBy {
                lhs: left,
                terms: list,
            },
        );
        Ok(node)
    }

    pub(crate) fn parse_call(&mut self, node: NodeId, left: NodeId) -> Result<NodeId, Error> {
        let mut args = Vec::new();
        let mut partial = false;
        if self.cur_sym != Sym::RParen {
            loop {
                let cur = self.raw.node(self.cur_node);
                if self.cur_sym == Sym::Question
                    && matches!(cur.kind, RawKind::Operator(Op::Question))
                {
                    partial = true;
                    args.push(self.cur_node);
                    self.advance(Some(Sym::Question), false)?;
                } else {
                    let arg = self.expression(0)?;
                    args.push(arg);
                }
                if self.cur_sym != Sym::Comma {
                    break;
                }
                self.advance(Some(Sym::Comma), false)?;
            }
        }
        self.advance(Some(Sym::RParen), true)?;
        let is_lambda = match self.raw.node(left).kind {
            RawKind::Name(t) => {
                let bytes = self.text.get(t);
                bytes == b"function" || bytes == [0xCE, 0xBB]
            }
            _ => false,
        };
        if is_lambda {
            for (index, &arg) in args.iter().enumerate() {
                let n = self.raw.node(arg);
                if !matches!(n.kind, RawKind::Variable(_)) {
                    let mut err = Error::new(ErrorCode::S0208, n.pos);
                    if let Some(tok) = self.raw_value(arg) {
                        err = err.with_token(tok);
                    }
                    err = err.with_value(ErrorValue::Number((index as f64) + 1.0));
                    return Err(err);
                }
            }
            let mut sig_id = NO_SIGNATURE;
            if self.cur_sym == Sym::Lt {
                let sig_pos = self.cur_pos();
                let mut sig: Vec<u8> = vec![b'<'];
                let mut depth = 1i32;
                while depth > 0 && self.cur_sym != Sym::LBrace && self.cur_sym != Sym::End {
                    self.advance(None, false)?;
                    match self.cur_sym {
                        Sym::Gt => depth = depth.saturating_sub(1),
                        Sym::Lt => depth = depth.saturating_add(1),
                        _ => {}
                    }
                    let value_bytes = self.token_value_bytes(self.cur_node);
                    sig.extend_from_slice(&value_bytes);
                }
                self.advance(Some(Sym::Gt), false)?;
                match parse_signature(&sig) {
                    Ok(signature) => {
                        sig_id = SignatureId(self.signatures.len() as u32);
                        self.signatures.push(signature);
                    }
                    Err(e) => {
                        let pos = sig_pos
                            .unwrap_or(0)
                            .saturating_add(u32::try_from(e.offset).unwrap_or(0));
                        let code = match e.code {
                            SignatureErrorCode::S0401 => ErrorCode::S0401,
                            SignatureErrorCode::S0402 => ErrorCode::S0402,
                        };
                        let mut err = Error::at(code, pos);
                        if let Some(value) = e.value {
                            err = err.with_value(ErrorValue::String(value));
                        }
                        return Err(err);
                    }
                }
            }
            self.advance(Some(Sym::LBrace), false)?;
            let body = self.expression(0)?;
            self.advance(Some(Sym::RBrace), false)?;
            let arguments = self.raw.add_node_list(args);
            self.raw.set_kind(
                node,
                RawKind::Lambda {
                    arguments,
                    body,
                    signature: sig_id,
                },
            );
            return Ok(node);
        }
        let arguments = self.raw.add_node_list(args);
        self.raw.set_kind(
            node,
            if partial {
                RawKind::Partial {
                    procedure: left,
                    arguments,
                }
            } else {
                RawKind::Function {
                    procedure: left,
                    arguments,
                }
            },
        );
        Ok(node)
    }

    pub(crate) fn token_value_bytes(&self, id: NodeId) -> Vec<u8> {
        let node = self.raw.node(id);
        match node.kind {
            RawKind::Name(t) | RawKind::Variable(t) | RawKind::String(t) => {
                self.text.get(t).to_vec()
            }
            RawKind::TemplateText(t) => self.text.get(t).to_vec(),
            RawKind::Number(n) => {
                let mut out = Vec::new();
                match n {
                    NumLit::Int(v) => {
                        let store = Store::new(0);
                        append_number(&store, jsonata_value::Val::Int(v), &mut out);
                    }
                    NumLit::Num(v) => {
                        let store = Store::new(0);
                        append_number(&store, jsonata_value::Val::Num(v), &mut out);
                    }
                    NumLit::Big(r) => out.extend_from_slice(self.text.get(r)),
                }
                out
            }
            RawKind::Value(ValueLit::Bool(true)) => b"true".to_vec(),
            RawKind::Value(ValueLit::Bool(false)) => b"false".to_vec(),
            RawKind::Value(ValueLit::Null) => b"null".to_vec(),
            RawKind::Regex { pattern, flags } => {
                let mut out = Vec::new();
                out.push(b'/');
                out.extend_from_slice(self.text.get(pattern));
                out.push(b'/');
                out.extend_from_slice(flags.as_bytes());
                out
            }
            RawKind::Operator(op) => op.bytes().to_vec(),
            RawKind::TemplateStart(open) | RawKind::Template { open, .. } => {
                open.open_bytes().to_vec()
            }
            RawKind::TemplateEnd(open) => open.close_bytes().to_vec(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn parse_elvis(&mut self, node: NodeId, left: NodeId) -> Result<NodeId, Error> {
        let otherwise = self.expression(0)?;
        self.raw.set_kind(
            node,
            RawKind::Condition {
                op: ConditionOp::Elvis,
                condition: left,
                then: left,
                otherwise: Some(otherwise),
            },
        );
        Ok(node)
    }

    pub(crate) fn parse_coalesce(&mut self, node: NodeId, left: NodeId) -> Result<NodeId, Error> {
        let exists = self.text.add(b"exists");
        let proc = self.raw.add_node(RawKind::Variable(exists), None);
        let args = self.raw.add_node_list(vec![left]);
        let cond = self.raw.add_node(
            RawKind::Function {
                procedure: proc,
                arguments: args,
            },
            None,
        );
        let otherwise = self.expression(0)?;
        self.raw.set_kind(
            node,
            RawKind::Condition {
                op: ConditionOp::Coalesce,
                condition: cond,
                then: left,
                otherwise: Some(otherwise),
            },
        );
        Ok(node)
    }

    pub(crate) fn parse_ternary(&mut self, node: NodeId, left: NodeId) -> Result<NodeId, Error> {
        let then = self.expression(0)?;
        let mut otherwise = None;
        if self.cur_sym == Sym::Colon {
            self.advance(Some(Sym::Colon), false)?;
            otherwise = Some(self.expression(0)?);
        }
        self.raw.set_kind(
            node,
            RawKind::Condition {
                op: ConditionOp::Question,
                condition: left,
                then,
                otherwise,
            },
        );
        Ok(node)
    }

    pub(crate) fn parse_bind(&mut self, node: NodeId, left: NodeId) -> Result<NodeId, Error> {
        if !matches!(self.raw.node(left).kind, RawKind::Variable(_)) {
            let n = self.raw.node(left);
            let mut err = Error::new(ErrorCode::S0212, n.pos);
            if let Some(tok) = self.raw_value(left) {
                err = err.with_token(tok);
            }
            return Err(err);
        }
        let rhs = self.expression(9)?;
        self.raw.set_kind(
            node,
            RawKind::Binary {
                op: RawBinaryOp::Bind,
                lhs: left,
                rhs,
            },
        );
        Ok(node)
    }

    pub(crate) fn parse_bind_var(
        &mut self,
        node: NodeId,
        left: NodeId,
        op: RawBinaryOp,
        label: Sym,
    ) -> Result<NodeId, Error> {
        let rhs = self.expression(80)?;
        if !matches!(self.raw.node(rhs).kind, RawKind::Variable(_)) {
            let n = self.raw.node(rhs);
            return Err(Error::new(ErrorCode::S0214, n.pos)
                .with_token(ErrorValue::from_bytes(label.label().as_bytes())));
        }
        self.raw
            .set_kind(node, RawKind::Binary { op, lhs: left, rhs });
        Ok(node)
    }
}
