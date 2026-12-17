//! Location paths and path steps.

use jsonata_parser::{List, NodeFlags, NodeId, NodeKind, Stage};
use jsonata_value::{ArrFlags, Val};

use crate::err::Fault;
use crate::interp::Interp;

impl Interp<'_> {
    pub(crate) fn eval_path(
        &mut self,
        prog: &crate::compile::Compiled,
        node_id: NodeId,
        steps: List,
        env: u32,
        input: Val,
    ) -> Result<Val, Fault> {
        let steps = prog.program.node_list(steps);
        let path_extras = prog.program.extras(node_id);
        let Some(&first_id) = steps.first() else {
            return Ok(Val::Undef);
        };
        let Some(first) = prog.program.node(first_id) else {
            return Ok(Val::Undef);
        };
        let first_extras = prog.program.extras(first_id);
        let first_flags = first_extras.map_or(NodeFlags::EMPTY, |e| e.flags);
        let first_is_variable = matches!(first.kind, NodeKind::Variable { .. });
        let first_needs_sequence = first_is_variable
            || matches!(first.kind, NodeKind::Sort { .. })
            || first_flags.contains(NodeFlags::TUPLE)
            || first_flags.contains(NodeFlags::CONS_ARRAY);
        let mut input_sequence = if matches!(input, Val::Arr(_)) {
            if first_is_variable {
                let one = [input];
                self.put_arr(&one, ArrFlags::SEQUENCE)?
            } else {
                input
            }
        } else if first_needs_sequence {
            let one = [input];
            self.put_arr(&one, ArrFlags::SEQUENCE)?
        } else {
            input
        };
        let mut result_sequence = Val::Undef;
        let mut tuple_bindings = Val::Undef;
        let mut has_tuple = false;
        let mut is_tuple_stream = false;
        for (ii, &step_id) in steps.iter().enumerate() {
            self.tick()?;
            let Some(step) = prog.program.node(step_id) else {
                continue;
            };
            let step_extras = prog.program.extras(step_id);
            let step_flags = step_extras.map_or(NodeFlags::EMPTY, |e| e.flags);
            if step_flags.contains(NodeFlags::TUPLE) {
                is_tuple_stream = true;
            }
            let has_focus = step_extras.is_some_and(|e| e.focus.is_some());
            if ii == 0 && step_flags.contains(NodeFlags::CONS_ARRAY) {
                result_sequence = self.evaluate(prog, step_id, input_sequence, env)?;
            } else if is_tuple_stream {
                let tuple_input = if matches!(input_sequence, Val::Arr(_)) {
                    input_sequence
                } else {
                    let one = [input_sequence];
                    self.put_arr(&one, ArrFlags::SEQUENCE)?
                };
                tuple_bindings = self.eval_tuple_step(
                    prog,
                    step_id,
                    tuple_input,
                    tuple_bindings,
                    has_tuple,
                    env,
                )?;
                has_tuple = true;
            } else {
                result_sequence = self.eval_step(
                    prog,
                    step_id,
                    step,
                    step_extras,
                    input_sequence,
                    env,
                    ii + 1 == steps.len(),
                )?;
            }
            if !is_tuple_stream {
                if result_sequence == Val::Undef {
                    break;
                }
                if let Val::Arr(id) = result_sequence
                    && self.store.arr_len_at(id) == 0
                {
                    break;
                }
            }
            if !has_focus {
                input_sequence = result_sequence;
            }
        }
        if is_tuple_stream {
            if prog.program.flags(node_id).contains(NodeFlags::TUPLE) {
                result_sequence = tuple_bindings;
            } else {
                let mut out = self.tmp_vals();
                out.clear();
                if let Val::Arr(id) = tuple_bindings {
                    let cnt = self.store.arr_len_at(id);
                    for i in 0..cnt {
                        if i & 0xFFF == 0 {
                            self.tick()?;
                        }
                        let tup = self.store.arr_at_id(id, i);
                        if let Some(at) = self.store.obj_get(tup, b"@") {
                            out.push(at);
                        }
                    }
                }
                result_sequence = self.put_arr(&out, ArrFlags::SEQUENCE)?;
            }
        }
        let path_flags = path_extras.map_or(NodeFlags::EMPTY, |e| e.flags);
        if path_flags.contains(NodeFlags::KEEP_SINGLETON_ARRAY)
            || (path_flags.contains(NodeFlags::KEEP_ARRAY)
                && !matches!(result_sequence, Val::Arr(_)))
        {
            if let Val::Arr(id) = result_sequence {
                if self.store.arr_flags_at(id).contains(ArrFlags::CONS)
                    && !self.carr(result_sequence)
                {
                    let one = [result_sequence];
                    result_sequence =
                        self.put_arr(&one, ArrFlags::SEQUENCE | ArrFlags::KEEP_SINGLETON)?;
                } else {
                    self.store
                        .add_arr_flags(result_sequence, ArrFlags::KEEP_SINGLETON);
                }
            } else if result_sequence != Val::Undef {
                let one = [result_sequence];
                result_sequence =
                    self.put_arr(&one, ArrFlags::SEQUENCE | ArrFlags::KEEP_SINGLETON)?;
            }
        }
        if let Some(extra) = path_extras
            && let Some(group) = extra.group
        {
            let gin = if is_tuple_stream {
                tuple_bindings
            } else {
                result_sequence
            };
            result_sequence =
                self.eval_group(prog, node_id, group.pairs, group.position, gin, env)?;
        }
        Ok(result_sequence)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn eval_step(
        &mut self,
        prog: &crate::compile::Compiled,
        step_id: NodeId,
        step: &jsonata_parser::Node,
        step_extras: Option<&jsonata_parser::NodeExtras>,
        input: Val,
        env: u32,
        last_step: bool,
    ) -> Result<Val, Fault> {
        if matches!(step.kind, NodeKind::Sort { .. }) {
            let sort_input = if matches!(input, Val::Arr(_)) {
                input
            } else {
                let one = [input];
                self.put_arr(&one, ArrFlags::SEQUENCE)?
            };
            let mut result = self.eval_sort_expr(prog, step_id, sort_input, env)?;
            if let Some(stages) = step_extras.and_then(|e| e.stages) {
                result = self.eval_stages(prog, stages, result, env)?;
            }
            return Ok(result);
        }
        let stages = step_extras.and_then(|e| e.stages);
        let (arr_id, count) = match input {
            Val::Arr(id) => (Some(id), self.store.arr_len_at(id)),
            _ => (None, 1),
        };
        let mut results = self.tmp_vals();
        results.clear();
        for ii in 0..count {
            self.tick()?;
            let item = match arr_id {
                Some(id) => self.store.arr_at_id(id, ii),
                None => input,
            };
            let mut res = self.evaluate(prog, step_id, item, env)?;
            if let Some(stage_list) = stages {
                let stage_entries = prog.program.stage_list(stage_list);
                let len = stage_entries.len();
                for (ss, stage) in stage_entries.iter().enumerate() {
                    if let Stage::Filter { expression, .. } = *stage {
                        res = self.eval_filter(prog, expression, res, env, ss + 1 < len)?;
                    }
                }
            }
            if res != Val::Undef {
                results.push(res);
            }
        }
        if last_step
            && results.len() == 1
            && matches!(results[0], Val::Arr(_))
            && !self.carr(results[0])
        {
            return Ok(results[0]);
        }
        if results.len() == 1 && !matches!(results[0], Val::Arr(_)) {
            return Ok(results[0]);
        }
        let needs_flatten = results.iter().any(|&res| {
            matches!(res, Val::Arr(id) if !self.store.arr_flags_at(id).contains(ArrFlags::CONS))
        });
        if !needs_flatten {
            return self.put_arr(&results, ArrFlags::SEQUENCE);
        }
        let mut flat = self.tmp_vals();
        flat.clear();
        for &res in results.iter() {
            if let Val::Arr(id) = res
                && !self.store.arr_flags_at(id).contains(ArrFlags::CONS)
            {
                let cnt = self.store.arr_len_at(id);
                for j in 0..cnt {
                    flat.push(self.store.arr_at_id(id, j));
                }
                continue;
            }
            flat.push(res);
        }
        if flat.len() == 1 && flat[0] != Val::Undef && !matches!(flat[0], Val::Arr(_)) {
            return Ok(flat[0]);
        }
        self.put_arr(&flat, ArrFlags::SEQUENCE)
    }

    pub(crate) fn eval_stages(
        &mut self,
        prog: &crate::compile::Compiled,
        stages_id: List,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let mut result = input;
        let stages = prog.program.stage_list(stages_id);
        for (ss, stage) in stages.iter().enumerate() {
            match *stage {
                Stage::Filter { expression, .. } => {
                    let chained = ss + 1 < stages.len()
                        && matches!(stages.get(ss + 1), Some(Stage::Filter { .. }));
                    result = self.eval_filter(prog, expression, result, env, chained)?;
                }
                Stage::Index { name, .. } => {
                    let mut out = self.tmp_vals();
                    out.clear();
                    if let Val::Arr(id) = result {
                        let cnt = self.store.arr_len_at(id);
                        for ee in 0..cnt {
                            if ee & 0xFFF == 0 {
                                self.tick()?;
                            }
                            let tup = self.store.arr_at_id(id, ee);
                            let mut b = self.tuple_copy(tup)?;
                            let label = prog.program.symbol_bytes(name);
                            self.tuple_set(&mut b, label, Val::Int(ee as i64))?;
                            let nt = self.put_tuple(&b)?;
                            out.push(nt);
                        }
                    }
                    let flags = self.store.arr_flags(result);
                    result = self.put_arr(&out, flags)?;
                }
            }
        }
        Ok(result)
    }

    pub(crate) fn floor_index(&self, v: Val) -> Option<i64> {
        let f = jsonata_value::to_f64(self.store, v);
        if !f.is_finite() {
            return None;
        }
        let f = f.floor();
        if !(-9.0e15..=9.0e15).contains(&f) {
            return None;
        }
        Some(f as i64)
    }
}
