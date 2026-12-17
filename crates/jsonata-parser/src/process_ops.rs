//! Post-processing helpers for individual AST node kinds.

use jsonata_value::{Val, from_f64};

use crate::ast::{
    NO_NODE, NO_SIGNATURE, NodeFlags, NodeId, NodeKind, Pair, Part, SignatureId, TemplateOpen,
    Term, ValueLit,
};
use crate::builder::{BGroup, Builder};
use crate::error::{Error, ErrorCode, ErrorValue};
use crate::raw::{RawArena, RawKind};
use crate::text::TextRef;

impl Builder {
    pub(crate) fn process_template(
        &mut self,
        pos: Option<u32>,
        open: TemplateOpen,
        raw_parts: u32,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let mut parts = Vec::new();
        let mut exprs = Vec::new();
        for &part in raw.part_list(raw_parts) {
            match part {
                Part::Text(t) => parts.push(Part::Text(t)),
                Part::Expression {
                    expression,
                    position,
                } => {
                    let processed = self.process(expression, raw)?;
                    exprs.push(processed);
                    parts.push(Part::Expression {
                        expression: processed,
                        position,
                    });
                }
            }
        }
        let list = self.add_part_list(parts);
        let id = self.add_node(NodeKind::Template { open, parts: list }, pos);
        for expr in exprs {
            self.push_ancestry(id, expr);
        }
        Ok(id)
    }

    pub(crate) fn process_array(
        &mut self,
        pos: Option<u32>,
        raw_items: u32,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let mut items = Vec::new();
        let count = raw.node_list(raw_items).len();
        for i in 0..count {
            let Some(item_id) = raw.node_list(raw_items).get(i).copied() else {
                continue;
            };
            let item = self.process(item_id, raw)?;
            items.push(item);
        }
        let list = self.add_node_list(items.clone());
        let id = self.add_node(NodeKind::Array { items: list }, pos);
        for item in items {
            self.push_ancestry(id, item);
        }
        Ok(id)
    }

    pub(crate) fn process_object(
        &mut self,
        pos: Option<u32>,
        raw_pairs: u32,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let mut pairs = Vec::new();
        let count = raw.pair_list(raw_pairs).len();
        for i in 0..count {
            let Some(pair) = raw.pair_list(raw_pairs).get(i).copied() else {
                continue;
            };
            let key = self.process(pair.key, raw)?;
            let value = self.process(pair.value, raw)?;
            pairs.push(Pair { key, value });
        }
        let list = self.add_pair_list(pairs.clone());
        let id = self.add_node(NodeKind::Object { pairs: list }, pos);
        for pair in &pairs {
            self.push_ancestry(id, pair.key);
            self.push_ancestry(id, pair.value);
        }
        Ok(id)
    }

    pub(crate) fn process_group(
        &mut self,
        pos: Option<u32>,
        lhs: NodeId,
        raw_pairs: u32,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let result = self.process(lhs, raw)?;
        if self.extra(result).and_then(|e| e.group).is_some() {
            return Err(Error::new(ErrorCode::S0210, pos));
        }
        let mut pairs = Vec::new();
        let count = raw.pair_list(raw_pairs).len();
        for i in 0..count {
            let Some(pair) = raw.pair_list(raw_pairs).get(i).copied() else {
                continue;
            };
            let key = self.process(pair.key, raw)?;
            let value = self.process(pair.value, raw)?;
            pairs.push(Pair { key, value });
        }
        let list = self.add_pair_list(pairs);
        if let Some(extra) = self.ensure_extra(result) {
            extra.group = Some(BGroup {
                pairs: list,
                position: pos,
            });
        }
        Ok(result)
    }

    pub(crate) fn process_block(
        &mut self,
        pos: Option<u32>,
        raw_exprs: u32,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let list = self.add_node_list(Vec::new());
        let id = self.add_node(NodeKind::Block { expressions: list }, pos);
        let count = raw.node_list(raw_exprs).len();
        for i in 0..count {
            let Some(item_id) = raw.node_list(raw_exprs).get(i).copied() else {
                continue;
            };
            let item = self.process(item_id, raw)?;
            let item = self.block_expression(id, item);
            self.node_list_push(list, item);
        }
        Ok(id)
    }

    pub(crate) fn block_expression(&mut self, block: NodeId, part: NodeId) -> NodeId {
        self.push_ancestry(block, part);
        let mut cons = self.flags_of(part).contains(NodeFlags::CONS_ARRAY);
        if !cons
            && let Some(NodeKind::Path { steps }) = self.node(part).map(|n| n.kind)
            && let Some(first) = self.node_list_at(steps, 0)
            && self.flags_of(first).contains(NodeFlags::CONS_ARRAY)
        {
            cons = true;
        }
        if cons {
            self.set_flag(block, NodeFlags::CONS_ARRAY);
        }
        part
    }

    pub(crate) fn process_call(
        &mut self,
        pos: Option<u32>,
        procedure: NodeId,
        raw_arguments: u32,
        partial: bool,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let mut args = Vec::new();
        let count = raw.node_list(raw_arguments).len();
        for i in 0..count {
            let Some(arg_id) = raw.node_list(raw_arguments).get(i).copied() else {
                continue;
            };
            args.push(self.process(arg_id, raw)?);
        }
        let proc = self.process(procedure, raw)?;
        let list = self.add_node_list(args.clone());
        let kind = if partial {
            NodeKind::Partial {
                procedure: proc,
                arguments: list,
            }
        } else {
            NodeKind::Function {
                procedure: proc,
                arguments: list,
            }
        };
        let id = self.add_node(kind, pos);
        for arg in args {
            self.push_ancestry(id, arg);
        }
        Ok(id)
    }

    pub(crate) fn process_lambda(
        &mut self,
        pos: Option<u32>,
        raw_arguments: u32,
        body_raw: NodeId,
        signature: SignatureId,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let mut args = Vec::new();
        let count = raw.node_list(raw_arguments).len();
        for i in 0..count {
            let Some(arg_id) = raw.node_list(raw_arguments).get(i).copied() else {
                continue;
            };
            let arg = raw.node(arg_id);
            if let RawKind::Variable(t) = arg.kind {
                let symbol = self.intern_text(t);
                let node = self.add_node(NodeKind::Variable { symbol }, arg.pos);
                if arg.keep_array {
                    self.set_flag(node, NodeFlags::KEEP_ARRAY);
                }
                args.push(node);
            }
        }
        let body = self.process(body_raw, raw)?;
        let body = self.tail_call_optimize(body);
        let list = self.add_node_list(args);
        let id = self.add_node(
            NodeKind::Lambda {
                arguments: list,
                body,
            },
            pos,
        );
        if signature != NO_SIGNATURE
            && let Some(extra) = self.ensure_extra(id)
        {
            extra.signature = Some(signature);
        }
        Ok(id)
    }

    pub(crate) fn tail_call_optimize(&mut self, expr: NodeId) -> NodeId {
        let Some(node) = self.node(expr) else {
            return expr;
        };
        let extra = self.extra(expr);
        let has_pred = extra.and_then(|e| e.predicate).is_some();
        let has_group = extra.and_then(|e| e.group).is_some();
        let keep_array = extra.is_some_and(|e| e.flags.contains(NodeFlags::KEEP_ARRAY));
        if has_pred || has_group || keep_array {
            return expr;
        }
        match node.kind {
            NodeKind::Function { .. } => {
                let args = self.add_node_list(Vec::new());
                let thunk = self.add_node(
                    NodeKind::Lambda {
                        arguments: args,
                        body: expr,
                    },
                    node.pos,
                );
                self.set_flag(thunk, NodeFlags::THUNK);
                thunk
            }
            NodeKind::Condition {
                condition,
                then,
                otherwise,
            } => {
                let new_then = self.tail_call_optimize(then);
                let new_else = if otherwise == NO_NODE {
                    NO_NODE
                } else {
                    self.tail_call_optimize(otherwise)
                };
                self.set_kind(
                    expr,
                    NodeKind::Condition {
                        condition,
                        then: new_then,
                        otherwise: new_else,
                    },
                );
                expr
            }
            NodeKind::Block { expressions } => {
                let len = self.node_list_len(expressions);
                if len > 0
                    && let Some(last) = self.node_list_at(expressions, len - 1)
                {
                    let new_last = self.tail_call_optimize(last);
                    if let Some(list) = self.node_lists.get_mut(expressions as usize)
                        && let Some(cell) = list.get_mut(len - 1)
                    {
                        *cell = new_last;
                    }
                }
                expr
            }
            _ => expr,
        }
    }

    pub(crate) fn process_condition(
        &mut self,
        pos: Option<u32>,
        condition_raw: NodeId,
        then_raw: NodeId,
        otherwise_raw: Option<NodeId>,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let condition = self.process(condition_raw, raw)?;
        let then = self.process(then_raw, raw)?;
        let otherwise = match otherwise_raw {
            Some(id) => self.process(id, raw)?,
            None => NO_NODE,
        };
        let id = self.add_node(
            NodeKind::Condition {
                condition,
                then,
                otherwise,
            },
            pos,
        );
        self.push_ancestry(id, condition);
        self.push_ancestry(id, then);
        if otherwise != NO_NODE {
            self.push_ancestry(id, otherwise);
        }
        Ok(id)
    }

    pub(crate) fn process_transform(
        &mut self,
        pos: Option<u32>,
        pattern_raw: NodeId,
        update_raw: NodeId,
        delete_raw: Option<NodeId>,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let pattern = self.process(pattern_raw, raw)?;
        let update = self.process(update_raw, raw)?;
        let delete = match delete_raw {
            Some(id) => self.process(id, raw)?,
            None => NO_NODE,
        };
        Ok(self.add_node(
            NodeKind::Transform {
                pattern,
                update,
                delete,
            },
            pos,
        ))
    }

    pub(crate) fn process_negate(
        &mut self,
        pos: Option<u32>,
        expr_raw: NodeId,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let child = self.process(expr_raw, raw)?;
        if let Some(node) = self.node(child) {
            match node.kind {
                NodeKind::Int(v) => {
                    let neg = if v == i64::MIN {
                        let val = from_f64(-(v as f64));
                        match val {
                            Val::Int(i) => NodeKind::Int(i),
                            Val::Num(f) => NodeKind::Num(f),
                            _ => NodeKind::Num(-(v as f64)),
                        }
                    } else {
                        NodeKind::Int(-v)
                    };
                    self.set_kind(child, neg);
                    return Ok(child);
                }
                NodeKind::Num(v) => {
                    let neg = match from_f64(-v) {
                        Val::Int(i) => NodeKind::Int(i),
                        Val::Num(f) => NodeKind::Num(f),
                        _ => NodeKind::Num(-v),
                    };
                    self.set_kind(child, neg);
                    return Ok(child);
                }
                NodeKind::Big(t) => {
                    let new_t = self.negate_big(t);
                    self.set_kind(child, NodeKind::Big(new_t));
                    return Ok(child);
                }
                _ => {}
            }
        }
        let id = self.add_node(NodeKind::Negate { expr: child }, pos);
        self.push_ancestry(id, child);
        Ok(id)
    }

    pub(crate) fn negate_big(&mut self, t: TextRef) -> TextRef {
        let bytes = self.text.get(t);
        if bytes.first() == Some(&b'-') {
            TextRef {
                off: t.off.saturating_add(1),
                len: t.len.saturating_sub(1),
            }
        } else {
            let mut owned = Vec::with_capacity(bytes.len().saturating_add(1));
            owned.push(b'-');
            owned.extend_from_slice(bytes);
            self.text.add(&owned)
        }
    }

    pub(crate) fn process_dot(
        &mut self,
        pos: Option<u32>,
        lhs: NodeId,
        rhs: NodeId,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let _ = pos;
        let lstep = self.process(lhs, raw)?;
        let lstep_kind = self.node(lstep).map(|n| n.kind);
        let result;
        let has_group = self.extra(lstep).and_then(|e| e.group).is_some();
        if matches!(lstep_kind, Some(NodeKind::Path { .. })) && has_group {
            let block_pos = raw.node(lhs).pos;
            let exprs = self.add_node_list(Vec::new());
            let block = self.add_node(NodeKind::Block { expressions: exprs }, block_pos);
            let be = self.block_expression(block, lstep);
            self.node_list_push(exprs, be);
            let steps = self.add_node_list(vec![block]);
            result = self.add_node(NodeKind::Path { steps }, None);
            self.push_ancestry(result, block);
        } else if matches!(lstep_kind, Some(NodeKind::Path { .. })) {
            result = lstep;
        } else {
            let steps = self.add_node_list(vec![lstep]);
            result = self.add_node(NodeKind::Path { steps }, None);
        }
        if let Some(NodeKind::Parent { slot }) = lstep_kind {
            let head = self.append_seeking_head(None, slot);
            if let Some(extra) = self.ensure_extra(result) {
                extra.seeking = Some(head);
            }
        }
        let validated_before = self.extra(result).is_some_and(|e| e.path_validated);
        let old_count = match self.node(result).map(|n| n.kind) {
            Some(NodeKind::Path { steps }) => self.node_list_len(steps),
            _ => 0,
        };
        let rest = self.process(rhs, raw)?;
        let rest_kind = self.node(rest).map(|n| n.kind);
        let Some(NodeKind::Path {
            steps: result_steps,
        }) = self.node(result).map(|n| n.kind)
        else {
            return Ok(result);
        };
        if let Some(NodeKind::Path { steps: rest_steps }) = rest_kind {
            let values = self
                .node_lists
                .get_mut(rest_steps as usize)
                .map(std::mem::take)
                .unwrap_or_default();
            self.node_list_extend(result_steps, &values);
        } else {
            if let Some(extra) = self.ensure_extra(rest)
                && let Some(predicate) = extra.predicate.take()
            {
                extra.stages = Some(predicate);
            }
            self.node_list_push(result_steps, rest);
        }
        // Validate newly added steps and convert string steps to names.
        let count = self.node_list_len(result_steps);
        let start = if validated_before {
            old_count.min(count)
        } else {
            0
        };
        for i in start..count {
            let Some(step_id) = self.node_list_at(result_steps, i) else {
                continue;
            };
            let Some(step) = self.node(step_id) else {
                continue;
            };
            match step.kind {
                NodeKind::Int(v) => {
                    return Err(Error::new(ErrorCode::S0213, step.pos)
                        .with_value(ErrorValue::Number(v as f64)));
                }
                NodeKind::Num(v) => {
                    return Err(
                        Error::new(ErrorCode::S0213, step.pos).with_value(ErrorValue::Number(v))
                    );
                }
                NodeKind::Big(t) => {
                    let f = std::str::from_utf8(self.text.get(t))
                        .ok()
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(f64::NAN);
                    return Err(
                        Error::new(ErrorCode::S0213, step.pos).with_value(ErrorValue::Number(f))
                    );
                }
                NodeKind::Value(ValueLit::Bool(b)) => {
                    return Err(
                        Error::new(ErrorCode::S0213, step.pos).with_value(ErrorValue::Bool(b))
                    );
                }
                NodeKind::Value(ValueLit::Null) => {
                    return Err(Error::new(ErrorCode::S0213, step.pos).with_value(ErrorValue::Null));
                }
                NodeKind::String { text } => {
                    let symbol = self.intern_text(text);
                    self.set_kind(step_id, NodeKind::Name { symbol });
                }
                _ => {}
            }
        }
        let mut keep_singleton = false;
        for i in start..count {
            if let Some(step_id) = self.node_list_at(result_steps, i)
                && self.flags_of(step_id).contains(NodeFlags::KEEP_ARRAY)
            {
                keep_singleton = true;
            }
        }
        if keep_singleton {
            self.set_flag(result, NodeFlags::KEEP_SINGLETON_ARRAY);
        }
        if count > 0 {
            if let Some(first_id) = self.node_list_at(result_steps, 0)
                && matches!(
                    self.node(first_id).map(|n| n.kind),
                    Some(NodeKind::Array { .. })
                )
            {
                self.set_flag(first_id, NodeFlags::CONS_ARRAY);
            }
            if let Some(last_id) = self.node_list_at(result_steps, count - 1)
                && matches!(
                    self.node(last_id).map(|n| n.kind),
                    Some(NodeKind::Array { .. })
                )
            {
                self.set_flag(last_id, NodeFlags::CONS_ARRAY);
            }
        }
        if let Some(extra) = self.ensure_extra(result) {
            extra.path_validated = true;
        }
        self.resolve_ancestry(result)?;
        Ok(result)
    }

    pub(crate) fn process_predicate(
        &mut self,
        pos: Option<u32>,
        lhs: NodeId,
        rhs: NodeId,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let result = self.process(lhs, raw)?;
        let mut step = result;
        let mut is_stages = false;
        if let Some(NodeKind::Path { steps }) = self.node(result).map(|n| n.kind) {
            let len = self.node_list_len(steps);
            if len > 0
                && let Some(last) = self.node_list_at(steps, len - 1)
            {
                step = last;
            }
            is_stages = true;
        }
        if self.extra(step).and_then(|e| e.group).is_some() {
            return Err(Error::new(ErrorCode::S0209, pos));
        }
        let predicate = self.process(rhs, raw)?;
        if self.extra(predicate).and_then(|e| e.seeking).is_some() {
            let slots = self.seeking_for(predicate)?;
            for slot in slots {
                let level = self.slots.get(slot.0 as usize).map_or(0, |slot| slot.level);
                if level == 1 {
                    self.seek_parent(step, slot)?;
                } else if let Some(s) = self.slots.get_mut(slot.0 as usize) {
                    s.level = s.level.saturating_sub(1);
                }
            }
            self.push_ancestry(step, predicate);
        }
        let entry = crate::ast::Stage::Filter {
            expression: predicate,
            position: pos,
        };
        let existing = if is_stages {
            self.extra(step).and_then(|e| e.stages)
        } else {
            self.extra(step).and_then(|e| e.predicate)
        };
        match existing {
            Some(list_id) => self.stage_list_push(list_id, entry),
            None => {
                let list_id = self.add_stage_list(vec![entry]);
                if let Some(extra) = self.ensure_extra(step) {
                    if is_stages {
                        extra.stages = Some(list_id);
                    } else {
                        extra.predicate = Some(list_id);
                    }
                }
            }
        }
        Ok(result)
    }

    pub(crate) fn process_bind(
        &mut self,
        pos: Option<u32>,
        lhs: NodeId,
        rhs: NodeId,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let l = self.process(lhs, raw)?;
        let r = self.process(rhs, raw)?;
        let id = self.add_node(NodeKind::Bind { lhs: l, rhs: r }, pos);
        self.push_ancestry(id, r);
        Ok(id)
    }

    pub(crate) fn process_focus(
        &mut self,
        pos: Option<u32>,
        keep_array: bool,
        lhs: NodeId,
        rhs: NodeId,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let result = self.process(lhs, raw)?;
        let mut step = result;
        if let Some(NodeKind::Path { steps }) = self.node(result).map(|n| n.kind) {
            let len = self.node_list_len(steps);
            if len > 0
                && let Some(last) = self.node_list_at(steps, len - 1)
            {
                step = last;
            }
        }
        let extra = self.extra(step);
        if extra.and_then(|e| e.stages).is_some() || extra.and_then(|e| e.predicate).is_some() {
            return Err(Error::new(ErrorCode::S0215, pos));
        }
        if matches!(self.node(step).map(|n| n.kind), Some(NodeKind::Sort { .. })) {
            return Err(Error::new(ErrorCode::S0216, pos));
        }
        if keep_array {
            self.set_flag(step, NodeFlags::KEEP_ARRAY);
        }
        let symbol = match raw.node(rhs).kind {
            RawKind::Variable(t) => self.intern_text(t),
            _ => self.intern_bytes(b""),
        };
        if let Some(extra) = self.ensure_extra(step) {
            extra.focus = Some(symbol);
            extra.flags.insert(NodeFlags::TUPLE);
        }
        Ok(result)
    }

    pub(crate) fn process_index(
        &mut self,
        pos: Option<u32>,
        lhs: NodeId,
        rhs: NodeId,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let result = self.process(lhs, raw)?;
        let mut step = result;
        let mut wrapped = result;
        if let Some(NodeKind::Path { steps }) = self.node(result).map(|n| n.kind) {
            let len = self.node_list_len(steps);
            if len > 0
                && let Some(last) = self.node_list_at(steps, len - 1)
            {
                step = last;
            }
        } else {
            let steps = self.add_node_list(vec![result]);
            wrapped = self.add_node(NodeKind::Path { steps }, None);
            if let Some(extra) = self.ensure_extra(step)
                && let Some(predicate) = extra.predicate.take()
            {
                extra.stages = Some(predicate);
            }
        }
        let symbol = match raw.node(rhs).kind {
            RawKind::Variable(t) => self.intern_text(t),
            _ => self.intern_bytes(b""),
        };
        let stages = self.extra(step).and_then(|e| e.stages);
        match stages {
            Some(list_id) => {
                self.stage_list_push(
                    list_id,
                    crate::ast::Stage::Index {
                        name: symbol,
                        position: pos,
                    },
                );
            }
            None => {
                if let Some(extra) = self.ensure_extra(step) {
                    extra.index = Some(symbol);
                }
            }
        }
        self.set_flag(step, NodeFlags::TUPLE);
        Ok(wrapped)
    }

    pub(crate) fn process_apply(
        &mut self,
        pos: Option<u32>,
        lhs: NodeId,
        rhs: NodeId,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let l = self.process(lhs, raw)?;
        let r = self.process(rhs, raw)?;
        let id = self.add_node(NodeKind::Apply { lhs: l, rhs: r }, pos);
        if self.flags_of(l).contains(NodeFlags::KEEP_ARRAY)
            || self.flags_of(r).contains(NodeFlags::KEEP_ARRAY)
        {
            self.set_flag(id, NodeFlags::KEEP_ARRAY);
        }
        Ok(id)
    }

    pub(crate) fn process_order_by(
        &mut self,
        pos: Option<u32>,
        lhs: NodeId,
        raw_terms: u32,
        raw: &RawArena,
    ) -> Result<NodeId, Error> {
        let lhs_processed = self.process(lhs, raw)?;
        let result = match self.node(lhs_processed).map(|n| n.kind) {
            Some(NodeKind::Path { .. }) => lhs_processed,
            _ => {
                let steps = self.add_node_list(vec![lhs_processed]);
                self.add_node(NodeKind::Path { steps }, None)
            }
        };
        let placeholder_terms = self.add_term_list(Vec::new());
        let sort = self.add_node(
            NodeKind::Sort {
                terms: placeholder_terms,
            },
            pos,
        );
        let mut terms = Vec::new();
        let count = raw.term_list(raw_terms).len();
        for i in 0..count {
            let Some(term) = raw.term_list(raw_terms).get(i).copied() else {
                continue;
            };
            let expression = self.process(term.expression, raw)?;
            self.push_ancestry(sort, expression);
            terms.push(Term {
                descending: term.descending,
                expression,
            });
        }
        let list = self.add_term_list(terms);
        self.set_kind(sort, NodeKind::Sort { terms: list });
        if let Some(NodeKind::Path { steps }) = self.node(result).map(|n| n.kind) {
            self.node_list_push(steps, sort);
        }
        self.resolve_ancestry(result)?;
        Ok(result)
    }
}
