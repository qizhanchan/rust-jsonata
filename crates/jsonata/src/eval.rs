//! Main AST evaluator dispatch.

use jsonata_parser::{NodeFlags, NodeId, NodeKind, Part, Symbol, ValueLit};
use jsonata_value::{ArrFlags, Val};

use crate::compile::Compiled;
use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

#[inline]
fn is_leaf_node(node: &jsonata_parser::Node) -> bool {
    matches!(
        node.kind,
        NodeKind::Name { .. }
            | NodeKind::Variable { .. }
            | NodeKind::String { .. }
            | NodeKind::Int(_)
            | NodeKind::Num(_)
            | NodeKind::Big(_)
            | NodeKind::Value(_)
            | NodeKind::Placeholder
            | NodeKind::Regex { .. }
            | NodeKind::Lambda { .. }
            | NodeKind::Transform { .. }
    )
}

impl Interp<'_> {
    pub(crate) fn evaluate(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let Some(node) = prog.program.node(node_id) else {
            return Ok(Val::Undef);
        };
        let extras = prog.program.extras(node_id);
        if is_leaf_node(node) && extras.is_none() {
            if self.state.depth >= self.state.max_depth {
                return Err(self.depth_error());
            }
            self.tick()?;
            let value = self.eval_leaf(prog, node_id, node, input, env)?;
            return Ok(self.normalize_node_result(NodeFlags::EMPTY, value));
        }
        self.ensure_depth_increment();
        let result = stacker::maybe_grow(128 * 1024, 1024 * 1024, || {
            self.guard()?;
            self.eval_node_body(prog, node_id, node, extras, input, env)
        });
        self.depth_decrement();
        result
    }

    #[inline(always)]
    fn eval_leaf(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        node: &jsonata_parser::Node,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        match &node.kind {
            NodeKind::Name { symbol } => Ok(self.eval_name(prog, *symbol, input)),
            NodeKind::Variable { symbol } => Ok(self.eval_variable(prog, *symbol, input, env)),
            NodeKind::String { text } => self.literal_value(prog, node_id, *text, false),
            NodeKind::Int(n) => Ok(Val::Int(*n)),
            NodeKind::Num(f) => Ok(jsonata_value::from_f64(*f)),
            NodeKind::Big(text) => self.literal_value(prog, node_id, *text, true),
            NodeKind::Value(ValueLit::Null) => Ok(Val::Null),
            NodeKind::Value(ValueLit::Bool(b)) => Ok(Val::Bool(*b)),
            NodeKind::Regex { pattern, .. } => {
                let pat = prog.program.text(*pattern);
                self.eval_regex(prog, node_id, pat, node.position)
            }
            NodeKind::Placeholder => Ok(Val::Undef),
            NodeKind::Lambda { arguments, body } => {
                Ok(self.eval_lambda(prog, node_id, node, *arguments, *body, input, env))
            }
            NodeKind::Transform {
                pattern,
                update,
                delete,
            } => Ok(self.eval_transform(prog, node_id, node, *pattern, *update, *delete, env)),
            _ => Ok(Val::Undef),
        }
    }

    fn eval_node_body(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        node: &jsonata_parser::Node,
        extras_ref: Option<&jsonata_parser::NodeExtras>,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let mut result = match &node.kind {
            NodeKind::Path { steps } => self.eval_path(prog, node_id, *steps, env, input)?,
            NodeKind::Name { .. }
            | NodeKind::Variable { .. }
            | NodeKind::String { .. }
            | NodeKind::Int(_)
            | NodeKind::Num(_)
            | NodeKind::Big(_)
            | NodeKind::Value(_)
            | NodeKind::Regex { .. }
            | NodeKind::Placeholder
            | NodeKind::Lambda { .. }
            | NodeKind::Transform { .. } => self.eval_leaf(prog, node_id, node, input, env)?,
            NodeKind::Wildcard => self.eval_wildcard(input)?,
            NodeKind::Descendant => self.eval_descendants(input)?,
            NodeKind::Parent { slot } => self.eval_parent(prog, *slot, env),
            NodeKind::Binary { op, lhs, rhs } => {
                self.eval_binary(prog, node, *op, *lhs, *rhs, input, env)?
            }
            NodeKind::Bind { lhs, rhs } => self.eval_bind(prog, node, *lhs, *rhs, input, env)?,
            NodeKind::Apply { lhs, rhs } => self.eval_apply(prog, node, *lhs, *rhs, input, env)?,
            NodeKind::Negate { expr } => self.eval_negate(prog, node, *expr, input, env)?,
            NodeKind::Array { items } => self.eval_array(prog, node_id, *items, input, env)?,
            NodeKind::Object { pairs } => {
                self.eval_object(prog, *pairs, node.position, input, env)?
            }
            NodeKind::Block { expressions } => self.eval_block(prog, *expressions, input, env)?,
            NodeKind::Function {
                procedure,
                arguments,
            } => self.call_function(
                prog,
                node_id,
                *procedure,
                *arguments,
                input,
                env,
                false,
                Val::Undef,
            )?,
            NodeKind::Partial {
                procedure,
                arguments,
            } => self.eval_partial(prog, node_id, node, *procedure, *arguments, input, env)?,
            NodeKind::Condition {
                condition,
                then,
                otherwise,
            } => self.eval_condition(prog, *condition, *then, *otherwise, input, env)?,
            NodeKind::Template { parts, .. } => self.eval_template(prog, *parts, input, env)?,
            NodeKind::Sort { .. } => self.eval_sort_expr(prog, node_id, input, env)?,
        };
        if let Some(extra) = extras_ref
            && let Some(pred_list) = extra.predicate
        {
            let stages = prog.program.stage_list(pred_list);
            for (i, stage) in stages.iter().enumerate() {
                if let jsonata_parser::Stage::Filter { expression, .. } = *stage {
                    result =
                        self.eval_filter(prog, expression, result, env, i + 1 < stages.len())?;
                }
            }
        }
        if !matches!(node.kind, NodeKind::Path { .. })
            && let Some(extra) = extras_ref
            && let Some(group) = extra.group
        {
            result = self.eval_group(prog, node_id, group.pairs, group.position, result, env)?;
        }
        let flags = extras_ref.map_or(NodeFlags::EMPTY, |e| e.flags);
        Ok(self.normalize_node_result(flags, result))
    }

    #[inline]
    fn literal_value(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        text: jsonata_parser::TextRef,
        big: bool,
    ) -> Result<Val, Fault> {
        if prog.id == 0
            && let Some(&cached) = self.state.literal_vals.get(node_id.index())
            && cached != Val::Undef
        {
            return Ok(cached);
        }
        let s = self.put_bytes(prog.program.text(text))?;
        Ok(if big { Val::Big(s) } else { Val::Str(s) })
    }

    #[inline]
    fn normalize_node_result(&mut self, flags: NodeFlags, res: Val) -> Val {
        if !matches!(res, Val::Arr(_)) {
            return res;
        }
        if !self.carr(res) || self.flag(res, ArrFlags::TUPLE_STREAM) {
            return res;
        }
        if flags.contains(NodeFlags::KEEP_ARRAY) {
            self.store.add_arr_flags(res, ArrFlags::KEEP_SINGLETON);
        }
        let len = self.store.arr_len(res);
        if len == 0 {
            return Val::Undef;
        }
        if len == 1 {
            if self.flag(res, ArrFlags::KEEP_SINGLETON) {
                return res;
            }
            return self.store.arr_at(res, 0);
        }
        res
    }

    // ---- literals and simple nodes ----------------------------------------

    #[inline]
    fn eval_name(&mut self, prog: &Compiled, symbol: Symbol, input: Val) -> Val {
        let bytes = prog.program.symbol_bytes(symbol);
        self.lookup_value(input, bytes)
    }

    #[inline]
    pub(crate) fn lookup_value(&mut self, input: Val, key: &[u8]) -> Val {
        if let Val::Obj(_) = input {
            return self.store.obj_get(input, key).unwrap_or(Val::Undef);
        }
        self.lookup_value_non_object(input, key)
    }

    fn lookup_value_non_object(&mut self, input: Val, key: &[u8]) -> Val {
        match input {
            Val::Arr(id) => {
                let mut out = self.tmp_vals();
                out.clear();
                let cnt = self.store.arr_len_at(id);
                for i in 0..cnt {
                    let item = self.store.arr_at_id(id, i);
                    let res = stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
                        self.lookup_value(item, key)
                    });
                    if res == Val::Undef {
                        continue;
                    }
                    if let Val::Arr(rid) = res {
                        let rc = self.store.arr_len_at(rid);
                        for j in 0..rc {
                            out.push(self.store.arr_at_id(rid, j));
                        }
                    } else {
                        out.push(res);
                    }
                }
                self.put_arr(&out, ArrFlags::SEQUENCE).unwrap_or(Val::Undef)
            }
            Val::Func(_) => {
                if let Some(m) = self.moment_of(input)
                    && let Some(method) = crate::builtins::moment_builtin::method_by_name(key)
                {
                    let arity = crate::builtins::moment_builtin::method_arity(method);
                    return self.new_func(crate::state::FuncValue::MomentMethod {
                        moment: m,
                        method,
                        arity,
                    });
                }
                Val::Undef
            }
            _ => Val::Undef,
        }
    }

    fn eval_variable(&mut self, prog: &Compiled, symbol: Symbol, input: Val, env: u32) -> Val {
        let bytes = prog.program.symbol_bytes(symbol);
        if bytes.is_empty() {
            if let Val::Arr(id) = input
                && self
                    .store
                    .arr_flags_at(id)
                    .contains(ArrFlags::OUTER_WRAPPER)
                && self.store.arr_len_at(id) > 0
            {
                return self.store.arr_at_id(id, 0);
            }
            return input;
        }
        let sym = self.global_sym(prog.id, symbol);
        self.lookup_sym(env, sym).unwrap_or(Val::Undef)
    }

    fn flatten_into(&mut self, v: Val, out: &mut Vec<Val>) -> Result<(), Fault> {
        if let Val::Arr(id) = v {
            let n = self.store.arr_len_at(id);
            for i in 0..n {
                let item = self.store.arr_at_id(id, i);
                self.flatten_into(item, out)?;
            }
        } else {
            out.push(v);
        }
        Ok(())
    }

    fn eval_wildcard(&mut self, input: Val) -> Result<Val, Fault> {
        let mut in_val = input;
        if let Val::Arr(id) = in_val
            && self
                .store
                .arr_flags_at(id)
                .contains(ArrFlags::OUTER_WRAPPER)
            && self.store.arr_len_at(id) > 0
        {
            in_val = self.store.arr_at_id(id, 0);
        }
        let mut results = self.tmp_vals();
        results.clear();
        // The reference starts with a sequence and appends array members via
        // fn.append, whose concat result is a plain array without the sequence
        // mark. Any array member therefore clears the sequence mark.
        let mut flags = ArrFlags::SEQUENCE;
        match in_val {
            Val::Obj(id) => {
                let cnt = self.store.obj_len_at(id);
                for i in 0..cnt {
                    let Some(e) = self.store.obj_entry(in_val, i).copied() else {
                        continue;
                    };
                    if matches!(e.val, Val::Arr(_)) {
                        flags = ArrFlags::EMPTY;
                        self.flatten_into(e.val, &mut results)?;
                    } else {
                        results.push(e.val);
                    }
                }
            }
            Val::Arr(id) => {
                let cnt = self.store.arr_len_at(id);
                for i in 0..cnt {
                    let v = self.store.arr_at_id(id, i);
                    if matches!(v, Val::Arr(_)) {
                        flags = ArrFlags::EMPTY;
                        self.flatten_into(v, &mut results)?;
                    } else {
                        results.push(v);
                    }
                }
            }
            _ => {}
        }
        self.put_arr(&results, flags)
    }

    fn recurse_descendants(&mut self, v: Val, out: &mut Vec<Val>) -> Result<(), Fault> {
        self.tick()?;
        match v {
            Val::Arr(id) => {
                let cnt = self.store.arr_len_at(id);
                for i in 0..cnt {
                    let item = self.store.arr_at_id(id, i);
                    stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
                        self.recurse_descendants(item, out)
                    })?;
                }
            }
            Val::Obj(id) => {
                out.push(v);
                let cnt = self.store.obj_len_at(id);
                for i in 0..cnt {
                    let Some(e) = self.store.obj_entry(v, i).copied() else {
                        continue;
                    };
                    stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
                        self.recurse_descendants(e.val, out)
                    })?;
                }
            }
            Val::Func(_) => {}
            _ => out.push(v),
        }
        Ok(())
    }

    fn eval_descendants(&mut self, input: Val) -> Result<Val, Fault> {
        if input == Val::Undef {
            return Ok(Val::Undef);
        }
        let mut out = self.tmp_vals();
        out.clear();
        self.recurse_descendants(input, &mut out)?;
        if out.len() == 1 {
            return Ok(out[0]);
        }
        self.put_arr(&out, ArrFlags::SEQUENCE)
    }

    fn eval_parent(&mut self, prog: &Compiled, slot_id: jsonata_parser::SlotId, env: u32) -> Val {
        let Some(slot) = prog.program.slot(slot_id) else {
            return Val::Undef;
        };
        let label = prog.program.symbol_bytes(slot.label);
        self.lookup_name(env, label).unwrap_or(Val::Undef)
    }

    fn eval_block(
        &mut self,
        prog: &Compiled,
        expressions: jsonata_parser::List,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let frame = self.new_frame(env);
        let exprs = prog.program.node_list(expressions);
        let mut result = Val::Undef;
        for &expr in exprs {
            result = self.evaluate(prog, expr, input, frame)?;
        }
        Ok(result)
    }

    fn eval_bind(
        &mut self,
        prog: &Compiled,
        node: &jsonata_parser::Node,
        lhs: NodeId,
        rhs: NodeId,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let v = self.evaluate(prog, rhs, input, env)?;
        if let Some(lhs_node) = prog.program.node(lhs)
            && let NodeKind::Variable { symbol } = lhs_node.kind
        {
            let sym = self.global_sym(prog.id, symbol);
            self.bind_sym(env, sym, v);
            return Ok(v);
        }
        let mut e = Fault::new(ErrorCode::D2005);
        e.position = node.position;
        Err(e)
    }

    fn eval_condition(
        &mut self,
        prog: &Compiled,
        condition: NodeId,
        then: NodeId,
        otherwise: NodeId,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let rb = self.begin_rollback();
        let cond = match self.evaluate(prog, condition, input, env) {
            Ok(v) => v,
            Err(e) => {
                self.end_rollback(rb, false);
                return Err(e);
            }
        };
        let truth = match self.boolean_value(cond) {
            Ok(b) => b,
            Err(e) => {
                self.end_rollback(rb, false);
                return Err(e);
            }
        };
        self.end_rollback(rb, true);
        if truth {
            if then.0 == jsonata_parser::NO_NODE.0 {
                return Ok(Val::Undef);
            }
            return self.evaluate(prog, then, input, env);
        }
        if otherwise.0 != jsonata_parser::NO_NODE.0 {
            return self.evaluate(prog, otherwise, input, env);
        }
        Ok(Val::Undef)
    }

    fn eval_template(
        &mut self,
        prog: &Compiled,
        parts_list: jsonata_parser::List,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let parts = prog.program.part_list(parts_list);
        let mut out = self.tmp_bytes();
        out.clear();
        for part in parts {
            match *part {
                Part::Text(text) => {
                    out.extend_from_slice(prog.program.text(text));
                }
                Part::Expression {
                    expression,
                    position,
                } => {
                    let v = self.evaluate(prog, expression, input, env)?;
                    match self.cast_string(v) {
                        Ok(s) => out.extend_from_slice(self.store.bytes(s)),
                        Err(mut e) => {
                            if e.position.is_none() {
                                e.position = position;
                            }
                            return Err(e);
                        }
                    }
                }
            }
        }
        let s = self.put_bytes(&out)?;
        Ok(Val::Str(s))
    }

    fn eval_negate(
        &mut self,
        prog: &Compiled,
        node: &jsonata_parser::Node,
        expr: NodeId,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let v = self.evaluate(prog, expr, input, env)?;
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        if !self.is_numeric(v)? {
            let mut e = Fault::new(ErrorCode::D1002);
            e.position = node.position;
            e.token = Some(crate::err::ErrorValue::String(b"-".to_vec()));
            e.value = self.to_error_value(v);
            return Err(e);
        }
        Ok(jsonata_value::neg(self.store, v))
    }

    fn eval_array(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        items: jsonata_parser::List,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let item_list = prog.program.node_list(items);
        let mut out = self.tmp_vals();
        out.clear();
        for &item_id in item_list {
            self.tick()?;
            let v = self.evaluate(prog, item_id, input, env)?;
            if v == Val::Undef {
                continue;
            }
            let nested_ctor = prog
                .program
                .node(item_id)
                .is_some_and(|n| matches!(n.kind, NodeKind::Array { .. }));
            if nested_ctor {
                out.push(v);
                continue;
            }
            if let Val::Arr(id) = v {
                let cnt = self.store.arr_len_at(id);
                for j in 0..cnt {
                    out.push(self.store.arr_at_id(id, j));
                }
            } else {
                out.push(v);
            }
        }
        let flags = if prog.program.flags(node_id).contains(NodeFlags::CONS_ARRAY) {
            ArrFlags::CONS
        } else {
            ArrFlags::EMPTY
        };
        self.put_arr(&out, flags)
    }

    fn eval_regex(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        pattern: &[u8],
        pos: Option<u32>,
    ) -> Result<Val, Fault> {
        let slot = prog
            .regex_by_node
            .get(node_id.index())
            .copied()
            .unwrap_or(u32::MAX);
        if slot == u32::MAX {
            return Err(Fault::compile(ErrorCode::S0300, pos));
        }
        let pat = self.put_bytes(pattern)?;
        Ok(self.new_func(crate::state::FuncValue::Regex {
            prog_id: prog.id,
            slot,
            pattern: pat,
            pos,
        }))
    }
}
