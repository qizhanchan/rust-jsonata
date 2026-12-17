//! Binary operators and range construction.

use jsonata_parser::{BinaryOp, NodeId};
use jsonata_value::{ArrFlags, Val, add, compare_numbers, div, mul, rem, sub, to_f64};

use crate::compile::Compiled;
use crate::err::{ErrorCode, ErrorValue, Fault};
use crate::interp::Interp;

impl Interp<'_> {
    pub(crate) fn with_info(
        &self,
        mut err: Fault,
        pos: Option<u32>,
        token: Option<&str>,
        overwrite: bool,
    ) -> Fault {
        if let Some(p) = pos
            && (overwrite || err.position.is_none())
        {
            err.position = Some(p);
        }
        if let Some(tok) = token
            && (overwrite || err.token.is_none())
        {
            err.token = Some(ErrorValue::String(tok.as_bytes().to_vec()));
        }
        err
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn eval_binary(
        &mut self,
        prog: &Compiled,
        node: &jsonata_parser::Node,
        op: BinaryOp,
        lhs_id: NodeId,
        rhs_id: NodeId,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        let lhs = self.evaluate(prog, lhs_id, input, env)?;
        let pos = node.position;
        if matches!(op, BinaryOp::And | BinaryOp::Or) {
            let token = op.as_str();
            let ltruth = self
                .boolean_value(lhs)
                .map_err(|e| self.with_info(e, pos, Some(token), false))?;
            if op == BinaryOp::And && !ltruth {
                return Ok(Val::Bool(false));
            }
            if op == BinaryOp::Or && ltruth {
                return Ok(Val::Bool(true));
            }
            let rhs = self
                .evaluate(prog, rhs_id, input, env)
                .map_err(|e| self.with_info(e, pos, Some(token), false))?;
            let rtruth = self
                .boolean_value(rhs)
                .map_err(|e| self.with_info(e, pos, Some(token), false))?;
            return Ok(Val::Bool(rtruth));
        }
        let rhs = self.evaluate(prog, rhs_id, input, env)?;
        let token = op.as_str();
        let result = match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                self.eval_numeric_op(lhs, rhs, op)
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                if lhs == Val::Undef || rhs == Val::Undef {
                    Ok(Val::Bool(false))
                } else {
                    let eq = self.val_equal(lhs, rhs);
                    Ok(Val::Bool(if op == BinaryOp::Ne { !eq } else { eq }))
                }
            }
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                self.eval_comparison_op(lhs, rhs, op)
            }
            BinaryOp::Concat => self.eval_concat_op(lhs, rhs),
            BinaryOp::Range => self.eval_range_op(lhs, rhs),
            BinaryOp::In => self.eval_in_op(lhs, rhs),
            BinaryOp::And | BinaryOp::Or => Ok(Val::Undef),
        };
        result.map_err(|e| self.with_info(e, pos, Some(token), true))
    }

    fn eval_numeric_op(&self, lhs: Val, rhs: Val, op: BinaryOp) -> Result<Val, Fault> {
        let token = op.as_str();
        if lhs != Val::Undef && !self.is_numeric(lhs)? {
            let mut e = Fault::new(ErrorCode::T2001);
            e.token = Some(ErrorValue::String(token.as_bytes().to_vec()));
            e.value = self.to_error_value(lhs);
            return Err(e);
        }
        if rhs != Val::Undef && !self.is_numeric(rhs)? {
            let mut e = Fault::new(ErrorCode::T2002);
            e.token = Some(ErrorValue::String(token.as_bytes().to_vec()));
            e.value = self.to_error_value(rhs);
            return Err(e);
        }
        if lhs == Val::Undef || rhs == Val::Undef {
            return Ok(Val::Undef);
        }
        Ok(match op {
            BinaryOp::Add => add(self.store, lhs, rhs),
            BinaryOp::Sub => sub(self.store, lhs, rhs),
            BinaryOp::Mul => mul(self.store, lhs, rhs),
            BinaryOp::Div => div(self.store, lhs, rhs),
            BinaryOp::Mod => rem(self.store, lhs, rhs),
            _ => Val::Undef,
        })
    }

    fn type_category(&self, v: Val) -> u8 {
        match v {
            Val::Undef => 0,
            Val::Str(_) => 1,
            Val::Int(_) | Val::Num(_) | Val::Big(_) => 2,
            _ => 3,
        }
    }

    fn eval_comparison_op(&self, lhs: Val, rhs: Val, op: BinaryOp) -> Result<Val, Fault> {
        let token = op.as_str();
        let lt = self.type_category(lhs);
        let rt = self.type_category(rhs);
        let lcomp = lt <= 2;
        let rcomp = rt <= 2;
        if !lcomp || !rcomp {
            let bad = if lt != 1 && lt != 2 { lhs } else { rhs };
            let mut e = Fault::new(ErrorCode::T2010);
            e.token = Some(ErrorValue::String(token.as_bytes().to_vec()));
            e.value = self.to_error_value(bad);
            return Err(e);
        }
        if lt == 0 || rt == 0 {
            return Ok(Val::Undef);
        }
        if lt != rt {
            let mut e = Fault::new(ErrorCode::T2009);
            e.token = Some(ErrorValue::String(token.as_bytes().to_vec()));
            e.value = self.to_error_value(lhs);
            e.set_value2(self.to_error_value(rhs));
            return Err(e);
        }
        if lt == 1 {
            let (Val::Str(a), Val::Str(b)) = (lhs, rhs) else {
                return Ok(Val::Undef);
            };
            let cmp = self.store.str_compare(a, b);
            return Ok(compare_result(cmp, op));
        }
        if self.is_nan(lhs) || self.is_nan(rhs) {
            return Ok(Val::Bool(false));
        }
        let cmp = compare_numbers(self.store, lhs, rhs);
        Ok(compare_result(cmp, op))
    }

    fn eval_concat_op(&mut self, lhs: Val, rhs: Val) -> Result<Val, Fault> {
        let ls = self.cast_string(lhs)?;
        let rs = self.cast_string(rhs)?;
        if ls.is_empty() {
            return Ok(Val::Str(rs));
        }
        if rs.is_empty() {
            return Ok(Val::Str(ls));
        }
        let h = self
            .store
            .concat_str(ls, rs)
            .map_err(|e| self.wrap_store_error(e))?;
        Ok(Val::Str(h))
    }

    fn eval_in_op(&mut self, lhs: Val, rhs: Val) -> Result<Val, Fault> {
        if lhs == Val::Undef || rhs == Val::Undef {
            return Ok(Val::Bool(false));
        }
        if let Val::Arr(id) = rhs {
            let cnt = self.store.arr_len_at(id);
            for i in 0..cnt {
                if i & 0xFFF == 0 {
                    self.tick()?;
                }
                let item = self.store.arr_at_id(id, i);
                if self.strict_equal(lhs, item) {
                    return Ok(Val::Bool(true));
                }
            }
            return Ok(Val::Bool(false));
        }
        Ok(Val::Bool(self.strict_equal(lhs, rhs)))
    }

    pub(crate) fn is_integer_val(&self, v: Val) -> bool {
        match v {
            Val::Int(_) => true,
            Val::Num(f) => f.is_finite() && f.trunc() == f,
            Val::Big(s) => crate::value_ops::decimal_text_is_integer(self.store.bytes(s)),
            _ => false,
        }
    }

    fn eval_range_op(&mut self, lhs: Val, rhs: Val) -> Result<Val, Fault> {
        let lundef = lhs == Val::Undef;
        let rundef = rhs == Val::Undef;
        if !lundef && !self.is_integer_val(lhs) {
            let mut e = Fault::new(ErrorCode::T2003);
            e.value = self.to_error_value(lhs);
            return Err(e);
        }
        if !rundef && !self.is_integer_val(rhs) {
            let mut e = Fault::new(ErrorCode::T2004);
            e.value = self.to_error_value(rhs);
            return Err(e);
        }
        if lundef || rundef {
            return Ok(Val::Undef);
        }
        if compare_numbers(self.store, lhs, rhs) > 0 {
            return Ok(Val::Undef);
        }
        if let (Val::Int(li), Val::Int(ri)) = (lhs, rhs) {
            if ri < li {
                return Ok(Val::Undef);
            }
            let diff = (ri as i128) - (li as i128);
            if diff >= 10_000_000 {
                let size = add(self.store, sub(self.store, rhs, lhs), Val::Int(1));
                let mut e = Fault::new(ErrorCode::D2014);
                e.value = self.to_error_value(size);
                return Err(e);
            }
            let n = diff + 1;
            let mut vals = self.tmp_vals();
            vals.clear();
            for k in 0..n {
                if k & 0xFFF == 0 {
                    self.tick()?;
                }
                vals.push(Val::Int(li.saturating_add(k as i64)));
            }
            return self.put_arr(&vals, ArrFlags::SEQUENCE);
        }
        let f_l = to_f64(self.store, lhs);
        let f_r = to_f64(self.store, rhs);
        let size = f_r - f_l + 1.0;
        if size > 10_000_000.0 {
            let mut e = Fault::new(ErrorCode::D2014);
            e.value = self.to_error_value(jsonata_value::from_f64(size));
            return Err(e);
        }
        if !size.is_finite() || size < 1.0 {
            return Ok(Val::Undef);
        }
        let cnt = size as u64;
        let mut vals = self.tmp_vals();
        vals.clear();
        for k in 0..cnt {
            if k & 0xFFF == 0 {
                self.tick()?;
            }
            vals.push(jsonata_value::from_f64(f_l + k as f64));
        }
        self.put_arr(&vals, ArrFlags::SEQUENCE)
    }
}

fn compare_result(cmp: i32, op: BinaryOp) -> Val {
    let b = match op {
        BinaryOp::Lt => cmp < 0,
        BinaryOp::Le => cmp <= 0,
        BinaryOp::Gt => cmp > 0,
        BinaryOp::Ge => cmp >= 0,
        _ => return Val::Undef,
    };
    Val::Bool(b)
}
