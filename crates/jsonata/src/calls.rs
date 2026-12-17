//! Applying functions, tail-call trampoline and closures.

use std::sync::Arc;

use jsonata_parser::{NO_NODE, NodeId, NodeKind};
use jsonata_value::Val;

use crate::compile::Compiled;
use crate::err::{ErrorCode, ErrorValue, Fault};
use crate::interp::Interp;
use crate::signature::{ValidatedArgs, transform_signature};
use crate::state::FuncValue;
use crate::tables::BuiltinId;

type ThunkResult<'p> = Result<(Val, Option<&'p [u8]>, Option<u32>), Fault>;

impl<'a> Interp<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply(
        &mut self,
        proc: Val,
        args: &[Val],
        input: Val,
        env: u32,
        cur_prog: &Compiled,
        tok: Option<&[u8]>,
        pos: Option<u32>,
    ) -> Result<Val, Fault> {
        self.state.apply_depth = self.state.apply_depth.saturating_add(1);
        let result = stacker::maybe_grow(128 * 1024, 2 * 1024 * 1024, || {
            self.apply_guarded(proc, args, input, env, cur_prog, tok, pos)
        });
        self.state.apply_depth = self.state.apply_depth.saturating_sub(1);
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_guarded(
        &mut self,
        proc: Val,
        args: &[Val],
        input: Val,
        env: u32,
        cur_prog: &Compiled,
        tok: Option<&[u8]>,
        pos: Option<u32>,
    ) -> Result<Val, Fault> {
        if self.state.apply_depth > self.state.max_depth {
            return Err(self
                .err(ErrorCode::D1011)
                .with_value(ErrorValue::Number(self.state.max_depth as f64)));
        }
        self.tick()?;
        let base_frames = self.state.frames.len();
        let base_binds = self.state.binds.len();
        let base_funcs = self.state.funcs.len();
        let mut result = self.apply_inner(proc, args, input, env, cur_prog, tok, pos)?;
        loop {
            let thunk = match self.func_rec(result) {
                Some(FuncValue::Lambda {
                    prog_id,
                    node,
                    env,
                    input,
                    thunk: true,
                    ..
                }) => Some((*prog_id, *node, *input, *env)),
                _ => None,
            };
            let Some((pid, node, ti, te)) = thunk else {
                break;
            };
            let reclaimable = self.state.funcs.len() == base_funcs + 1
                && matches!(
                    result,
                    Val::Func(id) if id.get() as usize == base_funcs
                );
            let mut next_args = self.tmp_vals();
            next_args.clear();
            if pid == cur_prog.id {
                let (next, tok2, pos2) =
                    self.eval_thunk(cur_prog, pid, node, ti, te, &mut next_args)?;
                self.reclaim_tail(
                    reclaimable,
                    base_frames,
                    base_binds,
                    base_funcs,
                    next,
                    &next_args,
                );
                result = self.apply_inner(next, &next_args, ti, te, cur_prog, tok2, pos2)?;
            } else if pid == 0 {
                let root = self.root;
                let (next, tok2, pos2) =
                    self.eval_thunk(root, pid, node, ti, te, &mut next_args)?;
                self.reclaim_tail(
                    reclaimable,
                    base_frames,
                    base_binds,
                    base_funcs,
                    next,
                    &next_args,
                );
                result = self.apply_inner(next, &next_args, ti, te, root, tok2, pos2)?;
            } else {
                let arc = match self.state.eval_progs.get((pid - 1) as usize).cloned() {
                    Some(a) => a,
                    None => {
                        return Err(self.apply_err_info(Fault::new(ErrorCode::T1006), tok, pos));
                    }
                };
                let inner: &Compiled = &arc;
                let (next, tok2, pos2) =
                    self.eval_thunk(inner, pid, node, ti, te, &mut next_args)?;
                self.reclaim_tail(
                    reclaimable,
                    base_frames,
                    base_binds,
                    base_funcs,
                    next,
                    &next_args,
                );
                result = self.apply_inner(next, &next_args, ti, te, inner, tok2, pos2)?;
            }
        }
        Ok(result)
    }

    fn reclaim_tail(
        &mut self,
        reclaimable: bool,
        base_frames: usize,
        base_binds: usize,
        base_funcs: usize,
        next: Val,
        next_args: &[Val],
    ) {
        if !reclaimable || self.state.funcs.len() != base_funcs + 1 {
            return;
        }
        let next_is_old_lambda = match self.func_rec(next) {
            Some(FuncValue::Lambda { env: nenv, .. }) => (*nenv as usize) < base_frames,
            _ => false,
        };
        let next_safe = matches!(next, Val::Func(id) if (id.get() as usize) < base_funcs);
        let args_safe = next_args.iter().all(|v| match v {
            Val::Func(id) => (id.get() as usize) < base_funcs,
            _ => true,
        });
        if next_is_old_lambda && next_safe && args_safe {
            self.state.frames.truncate(base_frames);
            self.state.binds.truncate(base_binds);
            self.state.funcs.truncate(base_funcs);
        }
    }

    pub(crate) fn apply_err_info(
        &self,
        mut err: Fault,
        tok: Option<&[u8]>,
        pos: Option<u32>,
    ) -> Fault {
        if let Some(p) = pos {
            err.position = Some(p);
        }
        if let Some(t) = tok
            && err.token.is_none()
        {
            err.token = Some(ErrorValue::String(t.to_vec()));
        }
        err
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_inner(
        &mut self,
        proc: Val,
        args: &[Val],
        input: Val,
        env: u32,
        cur_prog: &Compiled,
        tok: Option<&[u8]>,
        pos: Option<u32>,
    ) -> Result<Val, Fault> {
        let rec = match self.func_rec(proc) {
            Some(r) => *r,
            None => {
                return Err(self.apply_err_info(Fault::new(ErrorCode::T1006), tok, pos));
            }
        };
        let rec_prog_id = match &rec {
            FuncValue::Lambda { prog_id, .. }
            | FuncValue::PartialLambda { prog_id, .. }
            | FuncValue::Transform { prog_id, .. }
            | FuncValue::Regex { prog_id, .. }
            | FuncValue::MatchNext { prog_id, .. } => Some(*prog_id),
            _ => None,
        };
        let mut arc_opt: Option<Arc<Compiled>> = None;
        if let Some(pid) = rec_prog_id
            && pid != cur_prog.id
            && pid != 0
        {
            match self.state.eval_progs.get((pid - 1) as usize).cloned() {
                Some(a) => arc_opt = Some(a),
                None => {
                    return Err(self.apply_err_info(Fault::new(ErrorCode::T1006), tok, pos));
                }
            }
        }
        let prog: &Compiled = if let Some(a) = arc_opt.as_deref() {
            a
        } else if rec_prog_id.is_some_and(|pid| pid == 0 && cur_prog.id != 0) {
            self.root
        } else {
            cur_prog
        };
        let mut validated: Option<ValidatedArgs> = None;
        match &rec {
            FuncValue::Builtin(id) => {
                if !(*id == BuiltinId::Sum
                    && self.state.profile == crate::profile::Profile::Decimal)
                    && let Some(sig) = crate::tables::builtin_signatures()
                        .get(id.index())
                        .and_then(|s| s.as_ref())
                {
                    self.validate_args_into(sig, args, input, &mut validated)
                        .map_err(|e| self.apply_err_info(e, tok, pos))?;
                }
            }
            FuncValue::Lambda { node, .. } => {
                if let Some(sig) = prog.program.lambda_signature(*node) {
                    self.validate_args_into(sig, args, input, &mut validated)
                        .map_err(|e| self.apply_err_info(e, tok, pos))?;
                }
            }
            FuncValue::Transform { .. } => {
                if let Some(sig) = transform_signature() {
                    self.validate_args_into(sig, args, input, &mut validated)
                        .map_err(|e| self.apply_err_info(e, tok, pos))?;
                }
            }
            _ => {}
        }
        let call_args: &[Val] = match &validated {
            Some(buffer) => buffer.as_slice(),
            None => args,
        };
        let result = match rec {
            FuncValue::Builtin(id) => self.call_builtin(id, call_args, input, env),
            FuncValue::Lambda {
                node,
                env: lenv,
                input: linput,
                ..
            } => self.apply_lambda_in(prog, node, lenv, linput, call_args),
            FuncValue::PartialLambda {
                node,
                env: lenv,
                input: linput,
                off,
                len,
                ..
            } => self.apply_partial_lambda_in(prog, node, lenv, linput, off, len, call_args),
            FuncValue::PartialCall {
                func,
                env: cenv,
                off,
                len,
                ..
            } => self.apply_partial_call(func, cenv, off, len, call_args, cur_prog),
            FuncValue::Transform {
                node, env: tenv, ..
            } => {
                if call_args.is_empty() {
                    Ok(Val::Undef)
                } else {
                    self.apply_transform(prog, node, tenv, call_args[0])
                }
            }
            FuncValue::Regex {
                slot,
                pattern,
                pos: rpos,
                ..
            } => self.apply_regex(prog, slot, pattern, rpos, call_args),
            FuncValue::Compose {
                first,
                second,
                env: cenv,
            } => {
                let arg = call_args.first().copied().unwrap_or(Val::Undef);
                let a1 = [arg];
                let mid = self.apply(first, &a1, Val::Null, cenv, cur_prog, Some(b"f"), None)?;
                let a2 = [mid];
                self.apply(second, &a2, Val::Null, cenv, cur_prog, Some(b"g"), None)
            }
            FuncValue::Wrap {
                func, env: wenv, ..
            } => self.apply(func, call_args, Val::Null, wenv, cur_prog, None, None),
            FuncValue::MatchNext {
                slot,
                pattern,
                text,
                next_from,
                next_units,
                pos: rpos,
                ..
            } => self.apply_match_next(prog, slot, pattern, text, next_from, next_units, rpos),
            FuncValue::MomentMethod { moment, method, .. } => {
                self.apply_moment_method(moment, method, call_args)
            }
            FuncValue::Moment { .. } => Err(Fault::new(ErrorCode::T1006)),
        };
        result.map_err(|e| self.apply_err_info(e, tok, pos))
    }

    fn eval_thunk<'p>(
        &mut self,
        prog: &'p Compiled,
        _prog_id: u32,
        node_id: NodeId,
        input: Val,
        env: u32,
        out_args: &mut Vec<Val>,
    ) -> ThunkResult<'p> {
        out_args.clear();
        let Some(body_node) = prog.program.node(node_id) else {
            return Ok((Val::Undef, None, None));
        };
        let NodeKind::Lambda { body, .. } = &body_node.kind else {
            return Ok((Val::Undef, None, None));
        };
        if body.0 == NO_NODE.0 {
            return Ok((Val::Undef, None, None));
        }
        let Some(call_node) = prog.program.node(*body) else {
            return Ok((Val::Undef, None, None));
        };
        let NodeKind::Function {
            procedure,
            arguments,
        } = &call_node.kind
        else {
            return Ok((Val::Undef, None, None));
        };
        let next = self.evaluate(prog, *procedure, input, env)?;
        let args = prog.program.node_list(*arguments);
        for &arg in args {
            let av = self.evaluate(prog, arg, input, env)?;
            out_args.push(av);
        }
        let tok = self.proc_token(prog, *procedure);
        let pos = prog.program.node(*procedure).and_then(|n| n.position);
        Ok((next, tok, pos))
    }

    fn apply_lambda_in(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        env: u32,
        input: Val,
        args: &[Val],
    ) -> Result<Val, Fault> {
        let frame = self.new_frame(env);
        let Some(node) = prog.program.node(node_id) else {
            return Ok(Val::Undef);
        };
        let NodeKind::Lambda {
            arguments, body, ..
        } = &node.kind
        else {
            return Ok(Val::Undef);
        };
        let params = prog.program.node_list(*arguments);
        for (i, &param_id) in params.iter().enumerate() {
            let Some(pnode) = prog.program.node(param_id) else {
                continue;
            };
            let NodeKind::Variable { symbol } = &pnode.kind else {
                continue;
            };
            let sym = self.global_sym(prog.id, *symbol);
            let av = args.get(i).copied().unwrap_or(Val::Undef);
            self.bind_sym(frame, sym, av);
        }
        self.evaluate(prog, *body, input, frame)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_partial_lambda_in(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        env: u32,
        input: Val,
        off: u32,
        len: u32,
        args: &[Val],
    ) -> Result<Val, Fault> {
        let frame = self.new_frame(env);
        let slot_start = off as usize;
        for i in 0..len as usize {
            let Some(slot) = self.state.partials.get(slot_start + i).copied() else {
                continue;
            };
            let av = args.get(i).copied().unwrap_or(Val::Undef);
            self.bind_sym(frame, slot.sym, av);
        }
        let Some(node) = prog.program.node(node_id) else {
            return Ok(Val::Undef);
        };
        let NodeKind::Lambda { body, .. } = &node.kind else {
            return Ok(Val::Undef);
        };
        self.evaluate(prog, *body, input, frame)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_partial_call(
        &mut self,
        func: Val,
        env: u32,
        off: u32,
        len: u32,
        args: &[Val],
        cur_prog: &Compiled,
    ) -> Result<Val, Fault> {
        let mut full = self.tmp_vals();
        full.clear();
        let mut next_arg = 0usize;
        for i in 0..len as usize {
            let Some(slot) = self.state.partials.get(off as usize + i).copied() else {
                continue;
            };
            if slot.is_placeholder {
                let av = args.get(next_arg).copied().unwrap_or(Val::Undef);
                next_arg += 1;
                full.push(av);
            } else {
                full.push(slot.val);
            }
        }
        let child = self.new_frame(env);
        self.call_raw(func, &full, Val::Undef, child, cur_prog)
    }

    fn call_raw(
        &mut self,
        proc: Val,
        args: &[Val],
        input: Val,
        env: u32,
        cur_prog: &Compiled,
    ) -> Result<Val, Fault> {
        let rec = match self.func_rec(proc) {
            Some(r) => *r,
            None => return Err(Fault::new(ErrorCode::T1006)),
        };
        let rec_prog_id = match &rec {
            FuncValue::Lambda { prog_id, .. } => Some(*prog_id),
            _ => None,
        };
        let mut arc_opt: Option<Arc<Compiled>> = None;
        if let Some(pid) = rec_prog_id
            && pid != cur_prog.id
            && pid != 0
        {
            arc_opt = self.state.eval_progs.get((pid - 1) as usize).cloned();
        }
        let prog: &Compiled = if let Some(a) = arc_opt.as_deref() {
            a
        } else if rec_prog_id.is_some_and(|pid| pid == 0 && cur_prog.id != 0) {
            self.root
        } else {
            cur_prog
        };
        match rec {
            FuncValue::Builtin(id) => self.call_builtin(id, args, input, env),
            FuncValue::Transform {
                node, env: tenv, ..
            } => {
                if args.is_empty() {
                    Ok(Val::Undef)
                } else {
                    self.apply_transform(prog, node, tenv, args[0])
                }
            }
            FuncValue::Regex {
                slot, pattern, pos, ..
            } => self.apply_regex(prog, slot, pattern, pos, args),
            FuncValue::Compose {
                first,
                second,
                env: cenv,
            } => {
                let arg = args.first().copied().unwrap_or(Val::Undef);
                let a1 = [arg];
                let mid = self.apply(first, &a1, Val::Null, cenv, cur_prog, None, None)?;
                let a2 = [mid];
                self.apply(second, &a2, Val::Null, cenv, cur_prog, None, None)
            }
            FuncValue::Wrap {
                func, env: wenv, ..
            } => self.apply(func, args, Val::Null, wenv, cur_prog, None, None),
            FuncValue::Lambda {
                node,
                env: lenv,
                input: linput,
                ..
            } => self.apply_lambda_in(prog, node, lenv, linput, args),
            FuncValue::MomentMethod { moment, method, .. } => {
                self.apply_moment_method(moment, method, args)
            }
            _ => Err(Fault::new(ErrorCode::T1006)),
        }
    }
}
