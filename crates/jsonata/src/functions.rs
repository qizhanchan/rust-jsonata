//! Function calls, lambdas, partial application, signatures and tail calls.

use jsonata_parser::{NodeId, NodeKind, ValueLit};
use jsonata_value::Val;

use crate::compile::Compiled;
use crate::err::{ErrorCode, ErrorValue, Fault};
use crate::interp::Interp;
use crate::state::{FuncValue, PartialSlot};
use crate::tables::BUILTINS;

impl<'a> Interp<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn eval_lambda(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        node: &jsonata_parser::Node,
        arguments: jsonata_parser::List,
        body: NodeId,
        input: Val,
        env: u32,
    ) -> Val {
        let _ = (node, body);
        let arity = prog.program.node_list(arguments).len() as u16;
        let thunk = prog
            .program
            .flags(node_id)
            .contains(jsonata_parser::NodeFlags::THUNK);
        self.new_func(FuncValue::Lambda {
            prog_id: prog.id,
            node: node_id,
            env,
            input,
            arity,
            thunk,
        })
    }

    pub(crate) fn proc_token<'p>(&self, prog: &'p Compiled, proc_id: NodeId) -> Option<&'p [u8]> {
        let node = prog.program.node(proc_id)?;
        if let NodeKind::Path { steps } = node.kind {
            let steps = prog.program.node_list(steps);
            let first = *steps.first()?;
            return self.node_token(prog, first);
        }
        self.node_token(prog, proc_id)
    }

    fn node_token<'p>(&self, prog: &'p Compiled, id: NodeId) -> Option<&'p [u8]> {
        let node = prog.program.node(id)?;
        match node.kind {
            NodeKind::Name { symbol } | NodeKind::Variable { symbol } => {
                let b = prog.program.symbol_bytes(symbol);
                if b.is_empty() { None } else { Some(b) }
            }
            NodeKind::String { text } => Some(prog.program.text(text)),
            NodeKind::Big(t) => Some(prog.program.text(t)),
            NodeKind::Value(ValueLit::Bool(true)) => Some(b"true"),
            NodeKind::Value(ValueLit::Bool(false)) => Some(b"false"),
            NodeKind::Value(ValueLit::Null) => Some(b"null"),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn call_function(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        procedure: NodeId,
        arguments: jsonata_parser::List,
        input: Val,
        env: u32,
        has_context: bool,
        context: Val,
    ) -> Result<Val, Fault> {
        let proc = self.evaluate(prog, procedure, input, env)?;
        let pos = prog.program.node(node_id).and_then(|n| n.position);
        let tok = self.proc_token(prog, procedure);
        if proc == Val::Undef
            && let Some(help) = self.undef_call_hint(prog, procedure, env)?
        {
            let mut e = Fault::new(ErrorCode::T1005);
            e.position = pos;
            e.token = Some(ErrorValue::String(help));
            return Err(e);
        }
        let mut evaluated = self.tmp_vals();
        evaluated.clear();
        if has_context {
            evaluated.push(context);
        }
        let args = prog.program.node_list(arguments);
        for &arg in args {
            let mut av = self.evaluate(prog, arg, input, env)?;
            if self.is_callable(av) {
                let arity = self.get_arity(av);
                av = self.new_func(FuncValue::Wrap {
                    func: av,
                    env,
                    arity,
                });
            }
            evaluated.push(av);
        }
        self.apply(proc, &evaluated, input, env, prog, tok, pos)
    }

    fn undef_call_hint(
        &mut self,
        prog: &Compiled,
        proc_id: NodeId,
        env: u32,
    ) -> Result<Option<Vec<u8>>, Fault> {
        let Some(node) = prog.program.node(proc_id) else {
            return Ok(None);
        };
        let NodeKind::Path { steps } = node.kind else {
            return Ok(None);
        };
        let steps = prog.program.node_list(steps);
        let Some(&first_id) = steps.first() else {
            return Ok(None);
        };
        let Some(first) = prog.program.node(first_id) else {
            return Ok(None);
        };
        let name = match first.kind {
            NodeKind::Name { symbol } => prog.program.symbol_bytes(symbol).to_vec(),
            _ => return Ok(None),
        };
        if let Some(v) = self.lookup_name(env, &name)
            && self.js_truthy(v)?
        {
            return Ok(Some(name));
        }
        Ok(None)
    }

    pub(crate) fn eval_apply(
        &mut self,
        prog: &Compiled,
        node: &jsonata_parser::Node,
        lhs_id: NodeId,
        rhs_id: NodeId,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let lhs = self.evaluate(prog, lhs_id, input, env)?;
        let Some(rhs_node) = prog.program.node(rhs_id) else {
            return Ok(Val::Undef);
        };
        if let NodeKind::Function {
            procedure,
            arguments,
        } = &rhs_node.kind
        {
            return self.call_function(prog, rhs_id, *procedure, *arguments, input, env, true, lhs);
        }
        let func_val = self.evaluate(prog, rhs_id, input, env)?;
        if !self.is_callable(func_val) {
            let mut e = Fault::new(ErrorCode::T2006);
            e.position = node.position;
            e.value = self.to_error_value(func_val);
            return Err(e);
        }
        if self.is_callable(lhs) {
            return Ok(self.new_func(FuncValue::Compose {
                first: lhs,
                second: func_val,
                env,
            }));
        }
        let args = [lhs];
        self.apply(func_val, &args, Val::Null, env, prog, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn eval_partial(
        &mut self,
        prog: &Compiled,
        _node_id: NodeId,
        node: &jsonata_parser::Node,
        procedure: NodeId,
        arguments: jsonata_parser::List,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let args = prog.program.node_list(arguments);
        let mut vals = self.tmp_vals();
        vals.clear();
        let mut flags = self.tmp_bytes();
        flags.clear();
        for &arg in args {
            let is_placeholder = matches!(
                prog.program.node(arg).map(|n| n.kind),
                Some(NodeKind::Placeholder)
            );
            if is_placeholder {
                vals.push(Val::Undef);
                flags.push(1);
            } else {
                let av = self.evaluate(prog, arg, input, env)?;
                vals.push(av);
                flags.push(0);
            }
        }
        let proc = self.evaluate(prog, procedure, input, env)?;
        if proc == Val::Undef
            && let Some(help) = self.undef_call_hint(prog, procedure, env)?
        {
            let mut e = Fault::new(ErrorCode::T1007);
            e.position = node.position;
            e.token = Some(ErrorValue::String(help));
            return Err(e);
        }
        let prec = match self.func_rec(proc) {
            Some(r) => *r,
            None => {
                let tok = self.proc_token(prog, procedure);
                let mut e = Fault::new(ErrorCode::T1008);
                e.position = node.position;
                e.token = tok.map(|t| ErrorValue::String(t.to_vec()));
                return Err(e);
            }
        };
        if matches!(prec, FuncValue::Moment { .. }) {
            let tok = self.proc_token(prog, procedure);
            let mut e = Fault::new(ErrorCode::T1008);
            e.position = node.position;
            e.token = tok.map(|t| ErrorValue::String(t.to_vec()));
            return Err(e);
        }
        match prec {
            FuncValue::Lambda { .. } => self.partial_apply_lambda(&prec, &vals, &flags),
            _ => self.partial_apply_call(proc, &prec, &vals, &flags, env),
        }
    }

    fn partial_apply_lambda(
        &mut self,
        prec: &FuncValue,
        vals: &[Val],
        flags: &[u8],
    ) -> Result<Val, Fault> {
        let FuncValue::Lambda {
            prog_id,
            node,
            env,
            input,
            ..
        } = *prec
        else {
            return Err(Fault::new(ErrorCode::T1008));
        };
        let prog_arc = if prog_id == 0 {
            None
        } else {
            self.state.eval_progs.get((prog_id - 1) as usize).cloned()
        };
        let prog: &Compiled = if let Some(a) = prog_arc.as_deref() {
            a
        } else {
            self.root
        };
        let frame = self.new_frame(env);
        let off = self.state.partials.len() as u32;
        let mut len = 0u32;
        let Some(lambda_node) = prog.program.node(node) else {
            return Err(Fault::new(ErrorCode::T1008));
        };
        let NodeKind::Lambda { arguments, .. } = &lambda_node.kind else {
            return Err(Fault::new(ErrorCode::T1008));
        };
        let mut params_buf = self.pools.u32s.take();
        params_buf.clear();
        for &p in prog.program.node_list(*arguments) {
            params_buf.push(p.0);
        }
        for (i, &param_raw) in params_buf.iter().enumerate() {
            let param_id = NodeId(param_raw);
            let Some(pnode) = prog.program.node(param_id) else {
                continue;
            };
            let NodeKind::Variable { symbol } = pnode.kind else {
                continue;
            };
            let sym = self.global_sym(prog_id, symbol);
            if flags.get(i).copied().unwrap_or(0) != 0 {
                self.state.partials.push(PartialSlot {
                    is_placeholder: true,
                    val: Val::Undef,
                    sym,
                });
                len += 1;
            } else {
                let av = vals.get(i).copied().unwrap_or(Val::Undef);
                self.bind_sym(frame, sym, av);
            }
        }
        Ok(self.new_func(FuncValue::PartialLambda {
            prog_id,
            node,
            env: frame,
            input,
            off,
            len,
            arity: len as u16,
        }))
    }

    fn partial_apply_call(
        &mut self,
        proc: Val,
        prec: &FuncValue,
        vals: &[Val],
        flags: &[u8],
        env: u32,
    ) -> Result<Val, Fault> {
        if let FuncValue::PartialCall {
            func,
            env: old_env,
            off: old_off,
            len: old_len,
            ..
        } = *prec
        {
            let off = self.state.partials.len() as u32;
            let mut new_arg = 0usize;
            let mut placeholders = 0u16;
            let mut slots = Vec::new();
            for i in 0..old_len as usize {
                let Some(old) = self.state.partials.get(old_off as usize + i).copied() else {
                    continue;
                };
                if !old.is_placeholder {
                    slots.push(old);
                    continue;
                }
                let placeholder = flags.get(new_arg).copied().unwrap_or(0) != 0;
                if placeholder {
                    slots.push(PartialSlot {
                        is_placeholder: true,
                        val: Val::Undef,
                        sym: 0,
                    });
                    placeholders += 1;
                } else {
                    let av = vals.get(new_arg).copied().unwrap_or(Val::Undef);
                    slots.push(PartialSlot {
                        is_placeholder: false,
                        val: av,
                        sym: 0,
                    });
                }
                new_arg += 1;
            }
            let len = slots.len() as u32;
            self.state.partials.extend_from_slice(&slots);
            return Ok(self.new_func(FuncValue::PartialCall {
                func,
                env: old_env,
                off,
                len,
                arity: placeholders,
            }));
        }
        let arity = match prec {
            FuncValue::Builtin(id) => usize::from(BUILTINS[id.index()].arity),
            FuncValue::Transform { .. } | FuncValue::Regex { .. } | FuncValue::Compose { .. } => 1,
            _ => usize::from(prec.arity()),
        };
        let frame = self.new_frame(env);
        let off = self.state.partials.len() as u32;
        let mut placeholders = 0u16;
        for i in 0..arity {
            if flags.get(i).copied().unwrap_or(0) != 0 {
                self.state.partials.push(PartialSlot {
                    is_placeholder: true,
                    val: Val::Undef,
                    sym: 0,
                });
                placeholders += 1;
            } else {
                let av = vals.get(i).copied().unwrap_or(Val::Undef);
                self.state.partials.push(PartialSlot {
                    is_placeholder: false,
                    val: av,
                    sym: 0,
                });
            }
        }
        let _ = prec;
        Ok(self.new_func(FuncValue::PartialCall {
            func: proc,
            env: frame,
            off,
            len: arity as u32,
            arity: placeholders,
        }))
    }
}
