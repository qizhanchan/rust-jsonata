//! Post-parse AST processing (the reference parser's `processAST`).

use crate::ast::{NodeFlags, NodeId, NodeKind, Program};
use crate::builder::Builder;
use crate::error::{Error, ErrorCode, ErrorValue};
use crate::lexer::NumLit;
use crate::parser::Parsed;
use crate::raw::{RawArena, RawBinaryOp, RawKind, RawNode};

/// Returns the JSON AST `type` string for a processed node kind.
pub(crate) fn kind_type_name(kind: &NodeKind<u32>) -> &'static str {
    match kind {
        NodeKind::Name { .. } => "name",
        NodeKind::Variable { .. } => "variable",
        NodeKind::String { .. } => "string",
        NodeKind::Int(_) | NodeKind::Num(_) | NodeKind::Big(_) => "number",
        NodeKind::Value(_) => "value",
        NodeKind::Regex { .. } => "regex",
        NodeKind::Wildcard => "wildcard",
        NodeKind::Descendant => "descendant",
        NodeKind::Parent { .. } => "parent",
        NodeKind::Binary { .. } => "binary",
        NodeKind::Bind { .. } => "bind",
        NodeKind::Apply { .. } => "apply",
        NodeKind::Negate { .. } | NodeKind::Array { .. } | NodeKind::Object { .. } => "unary",
        NodeKind::Block { .. } => "block",
        NodeKind::Function { .. } => "function",
        NodeKind::Partial { .. } => "partial",
        NodeKind::Placeholder => "operator",
        NodeKind::Lambda { .. } => "lambda",
        NodeKind::Condition { .. } => "condition",
        NodeKind::Transform { .. } => "transform",
        NodeKind::Template { .. } => "template",
        NodeKind::Path { .. } => "path",
        NodeKind::Sort { .. } => "sort",
    }
}

fn decimal_bytes(mut value: u32) -> Vec<u8> {
    if value == 0 {
        return b"0".to_vec();
    }
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    while value > 0 {
        i -= 1;
        let d = (value % 10) as u8;
        value /= 10;
        if let Some(cell) = buf.get_mut(i) {
            *cell = b'0' + d;
        }
    }
    buf.get(i..).unwrap_or(&[]).to_vec()
}

/// Runs post-processing on the raw AST and builds an immutable program.
pub(crate) fn process_program(parsed: Parsed) -> Result<Program, Error> {
    let Parsed {
        raw,
        root,
        text,
        signatures,
    } = parsed;
    let mut builder = Builder::new(text, signatures);
    let root_processed = builder.process(root, &raw)?;
    if let Some(node) = builder.node(root_processed) {
        let seeking = builder
            .extra(root_processed)
            .and_then(|e| e.seeking)
            .is_some();
        if matches!(node.kind, NodeKind::Parent { .. }) || seeking {
            let type_name = kind_type_name(&node.kind);
            let err = Error::new(ErrorCode::S0217, node.pos)
                .with_token(ErrorValue::from_bytes(type_name.as_bytes()));
            return Err(err);
        }
    }
    Ok(builder.finalize(root_processed))
}

/// Post-processes without the top-level parent check so tests can inspect the
/// pools of otherwise rejected expressions.
#[cfg(test)]
pub(crate) fn process_program_for_test(parsed: Parsed) -> Result<Program, Error> {
    let Parsed {
        raw,
        root,
        text,
        signatures,
    } = parsed;
    let mut builder = Builder::new(text, signatures);
    let root_processed = builder.process(root, &raw)?;
    Ok(builder.finalize(root_processed))
}

impl Builder {
    pub(crate) fn process(&mut self, raw_id: NodeId, raw: &RawArena) -> Result<NodeId, Error> {
        stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
            let rn = raw.node(raw_id);
            let result = self.process_inner(rn, raw)?;
            if rn.keep_array {
                self.set_flag(result, NodeFlags::KEEP_ARRAY);
            }
            Ok(result)
        })
    }

    fn process_inner(&mut self, rn: RawNode, raw: &RawArena) -> Result<NodeId, Error> {
        match rn.kind {
            RawKind::End => {
                Err(Error::new(ErrorCode::S0207, rn.pos)
                    .with_token(ErrorValue::from_bytes(b"(end)")))
            }
            RawKind::Name(t) => {
                let symbol = self.intern_text(t);
                let step = self.add_node(NodeKind::Name { symbol }, rn.pos);
                if rn.keep_array {
                    self.set_flag(step, NodeFlags::KEEP_ARRAY);
                }
                let steps = self.add_node_list(vec![step]);
                let path = self.add_node(NodeKind::Path { steps }, None);
                if rn.keep_array {
                    self.set_flag(path, NodeFlags::KEEP_SINGLETON_ARRAY);
                }
                Ok(path)
            }
            RawKind::Variable(t) => {
                let symbol = self.intern_text(t);
                Ok(self.add_node(NodeKind::Variable { symbol }, rn.pos))
            }
            RawKind::String(t) => Ok(self.add_node(NodeKind::String { text: t }, rn.pos)),
            RawKind::Number(n) => {
                let kind = match n {
                    NumLit::Int(v) => NodeKind::Int(v),
                    NumLit::Num(v) => NodeKind::Num(v),
                    NumLit::Big(t) => NodeKind::Big(t),
                };
                Ok(self.add_node(kind, rn.pos))
            }
            RawKind::Value(v) => Ok(self.add_node(NodeKind::Value(v), rn.pos)),
            RawKind::Regex { pattern, flags } => {
                Ok(self.add_node(NodeKind::Regex { pattern, flags }, rn.pos))
            }
            RawKind::Wildcard => Ok(self.add_node(NodeKind::Wildcard, rn.pos)),
            RawKind::Descendant => Ok(self.add_node(NodeKind::Descendant, rn.pos)),
            RawKind::Parent => {
                let mut label = vec![b'!'];
                label.extend_from_slice(&decimal_bytes(self.ancestor_label));
                let symbol = self.intern_bytes(&label);
                let index = self.ancestor_index;
                let slot = self.add_slot(symbol, 1, index);
                self.ancestor_label = self.ancestor_label.saturating_add(1);
                self.ancestor_index = self.ancestor_index.saturating_add(1);
                let id = self.add_node(NodeKind::Parent { slot }, None);
                self.ancestry.push(id);
                Ok(id)
            }
            RawKind::Template { open, parts } => self.process_template(rn.pos, open, parts, raw),
            RawKind::Binary { op, lhs, rhs } => match op {
                RawBinaryOp::Dot => self.process_dot(rn.pos, lhs, rhs, raw),
                RawBinaryOp::Filter => self.process_predicate(rn.pos, lhs, rhs, raw),
                RawBinaryOp::Bind => self.process_bind(rn.pos, lhs, rhs, raw),
                RawBinaryOp::Focus => self.process_focus(rn.pos, rn.keep_array, lhs, rhs, raw),
                RawBinaryOp::Index => self.process_index(rn.pos, lhs, rhs, raw),
                RawBinaryOp::Apply => self.process_apply(rn.pos, lhs, rhs, raw),
                RawBinaryOp::Binary(bop) => {
                    let l = self.process(lhs, raw)?;
                    let r = self.process(rhs, raw)?;
                    let id = self.add_node(
                        NodeKind::Binary {
                            op: bop,
                            lhs: l,
                            rhs: r,
                        },
                        rn.pos,
                    );
                    self.push_ancestry(id, l);
                    self.push_ancestry(id, r);
                    Ok(id)
                }
            },
            RawKind::Object { lhs: None, pairs } => self.process_object(rn.pos, pairs, raw),
            RawKind::Object {
                lhs: Some(lhs),
                pairs,
            } => self.process_group(rn.pos, lhs, pairs, raw),
            RawKind::Array { items } => self.process_array(rn.pos, items, raw),
            RawKind::Block { expressions } => self.process_block(rn.pos, expressions, raw),
            RawKind::Function {
                procedure,
                arguments,
            } => self.process_call(rn.pos, procedure, arguments, false, raw),
            RawKind::Partial {
                procedure,
                arguments,
            } => self.process_call(rn.pos, procedure, arguments, true, raw),
            RawKind::Lambda {
                arguments,
                body,
                signature,
            } => self.process_lambda(rn.pos, arguments, body, signature, raw),
            RawKind::Condition {
                condition,
                then,
                otherwise,
                ..
            } => self.process_condition(rn.pos, condition, then, otherwise, raw),
            RawKind::Transform {
                pattern,
                update,
                delete,
            } => self.process_transform(rn.pos, pattern, update, delete, raw),
            RawKind::OrderBy { lhs, terms } => self.process_order_by(rn.pos, lhs, terms, raw),
            RawKind::Negate { expr } => self.process_negate(rn.pos, expr, raw),
            RawKind::Operator(op) => match op {
                crate::lexer::Op::And | crate::lexer::Op::Or | crate::lexer::Op::In => {
                    let symbol = self.intern_bytes(op.bytes());
                    let step = self.add_node(NodeKind::Name { symbol }, rn.pos);
                    if rn.keep_array {
                        self.set_flag(step, NodeFlags::KEEP_ARRAY);
                    }
                    let steps = self.add_node_list(vec![step]);
                    let path = self.add_node(NodeKind::Path { steps }, None);
                    if rn.keep_array {
                        self.set_flag(path, NodeFlags::KEEP_SINGLETON_ARRAY);
                    }
                    Ok(path)
                }
                crate::lexer::Op::Question => Ok(self.add_node(NodeKind::Placeholder, rn.pos)),
                _ => Err(Error::new(ErrorCode::S0201, rn.pos)
                    .with_token(ErrorValue::from_bytes(op.bytes()))),
            },
            RawKind::TemplateStart(_) | RawKind::TemplateText(_) | RawKind::TemplateEnd(_) => {
                Err(Error::new(ErrorCode::S0206, rn.pos))
            }
        }
    }
}
