//! Order-by clauses (`^`) and the `$sort` implementation.

use jsonata_parser::{NodeId, NodeKind, Term};
use jsonata_value::{ArrFlags, Val, compare_numbers};

use crate::compile::Compiled;
use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

fn sort_type(v: Val) -> u8 {
    match v {
        Val::Undef => 0,
        Val::Str(_) => 1,
        Val::Int(_) | Val::Num(_) | Val::Big(_) => 2,
        _ => 3,
    }
}

impl<'a> Interp<'a> {
    pub(crate) fn eval_sort_expr(
        &mut self,
        prog: &Compiled,
        node_id: NodeId,
        input: Val,
        env: u32,
    ) -> Result<Val, Fault> {
        if input == Val::Undef {
            return Ok(Val::Undef);
        }
        let is_tuple = matches!(input, Val::Arr(_)) && self.flag(input, ArrFlags::TUPLE_STREAM);
        let Val::Arr(id) = input else {
            return Ok(input);
        };
        let cnt = self.store.arr_len_at(id);
        if cnt <= 1 {
            if is_tuple {
                self.store.add_arr_flags(input, ArrFlags::TUPLE_STREAM);
            }
            return Ok(input);
        }
        let terms = match prog.program.node(node_id).map(|n| n.kind) {
            Some(NodeKind::Sort { terms }) => prog.program.term_list(terms),
            _ => &[],
        };
        let pos = prog.program.node(node_id).and_then(|n| n.position);
        let mut items = self.tmp_vals();
        items.clear();
        for i in 0..cnt {
            items.push(self.store.arr_at_id(id, i));
        }
        let sorted = self.merge_sort_terms(prog, terms, &items, env, is_tuple, pos)?;
        let flags = if is_tuple {
            ArrFlags::TUPLE_STREAM
        } else {
            ArrFlags::EMPTY
        };
        self.put_arr(&sorted, flags)
    }

    fn merge_sort_terms(
        &mut self,
        prog: &Compiled,
        terms: &[Term],
        items: &[Val],
        env: u32,
        is_tuple: bool,
        pos: Option<u32>,
    ) -> Result<crate::state::BufGuard<'a, Val>, Fault> {
        let mut src = self.tmp_vals();
        src.clear();
        src.extend_from_slice(items);
        let mut dst = self.tmp_vals();
        dst.clear();
        dst.resize(items.len(), Val::Undef);
        if src.len() <= 1 {
            return Ok(src);
        }
        let n = src.len();
        let mut width = 1usize;
        while width < n {
            let mut i = 0usize;
            while i < n {
                let mid = (i + width).min(n);
                let end = (i + width * 2).min(n);
                let mut l = i;
                let mut r = mid;
                let mut k = i;
                while l < mid && r < end {
                    self.tick()?;
                    let a = src[l];
                    let b = src[r];
                    let swap = self.compare_sort(prog, terms, a, b, env, is_tuple, pos)?;
                    if swap {
                        dst[k] = b;
                        r += 1;
                    } else {
                        dst[k] = a;
                        l += 1;
                    }
                    k += 1;
                }
                while l < mid {
                    dst[k] = src[l];
                    l += 1;
                    k += 1;
                }
                while r < end {
                    dst[k] = src[r];
                    r += 1;
                    k += 1;
                }
                i = end;
            }
            std::mem::swap(&mut *src, &mut *dst);
            width = width.saturating_mul(2);
        }
        // Return src (the final merged buffer). `dst` returns to the pool when
        // the guard drops.
        Ok(src)
    }

    #[allow(clippy::too_many_arguments)]
    fn compare_sort(
        &mut self,
        prog: &Compiled,
        terms: &[Term],
        a: Val,
        b: Val,
        env: u32,
        is_tuple: bool,
        pos: Option<u32>,
    ) -> Result<bool, Fault> {
        let mut comp: i32 = 0;
        let rb = self.begin_rollback();
        for term in terms {
            if comp != 0 {
                break;
            }
            let (actx, aenv) = if is_tuple {
                let aenv = self.frame_from_tuple(env, a);
                (self.tuple_get(a, b"@").unwrap_or(Val::Undef), aenv)
            } else {
                (a, env)
            };
            let aa = match self.evaluate(prog, term.expression, actx, aenv) {
                Ok(v) => v,
                Err(e) => {
                    self.end_rollback(rb, false);
                    return Err(e);
                }
            };
            let (bctx, benv) = if is_tuple {
                let benv = self.frame_from_tuple(env, b);
                (self.tuple_get(b, b"@").unwrap_or(Val::Undef), benv)
            } else {
                (b, env)
            };
            let bb = match self.evaluate(prog, term.expression, bctx, benv) {
                Ok(v) => v,
                Err(e) => {
                    self.end_rollback(rb, false);
                    return Err(e);
                }
            };
            let atype = sort_type(aa);
            let btype = sort_type(bb);
            if atype == 0 {
                comp = if btype == 0 { 0 } else { 1 };
                continue;
            }
            if btype == 0 {
                comp = -1;
                continue;
            }
            if (atype != 1 && atype != 2) || (btype != 1 && btype != 2) {
                let bad = if atype != 1 && atype != 2 { aa } else { bb };
                let mut e = Fault::new(ErrorCode::T2008);
                e.position = pos;
                e.value = self.to_error_value(bad);
                self.end_rollback(rb, false);
                return Err(e);
            }
            if atype != btype {
                let mut e = Fault::new(ErrorCode::T2007);
                e.position = pos;
                e.value = self.to_error_value(aa);
                e.set_value2(self.to_error_value(bb));
                self.end_rollback(rb, false);
                return Err(e);
            }
            if self.strict_equal(aa, bb) {
                continue;
            }
            let less = if atype == 2 {
                if !self.is_nan(aa) && !self.is_nan(bb) {
                    compare_numbers(self.store, aa, bb) < 0
                } else {
                    false
                }
            } else {
                if let (Val::Str(sa), Val::Str(sb)) = (aa, bb) {
                    self.store.str_compare(sa, sb) < 0
                } else {
                    false
                }
            };
            comp = if less { -1 } else { 1 };
            if term.descending {
                comp = -comp;
            }
        }
        self.end_rollback(rb, true);
        Ok(comp == 1)
    }

    /// Stable merge sort with a user-supplied comparison function (for `$sort`).
    pub(crate) fn merge_sort_with(
        &mut self,
        mut cmp: impl FnMut(&mut Self, Val, Val) -> Result<bool, Fault>,
        items: &[Val],
    ) -> Result<crate::state::BufGuard<'a, Val>, Fault> {
        let mut src = self.tmp_vals();
        src.clear();
        src.extend_from_slice(items);
        let mut dst = self.tmp_vals();
        dst.clear();
        dst.resize(items.len(), Val::Undef);
        if src.len() <= 1 {
            return Ok(src);
        }
        let n = src.len();
        let mut width = 1usize;
        while width < n {
            let mut i = 0usize;
            while i < n {
                let mid = (i + width).min(n);
                let end = (i + width * 2).min(n);
                let mut l = i;
                let mut r = mid;
                let mut k = i;
                while l < mid && r < end {
                    self.tick()?;
                    let a = src[l];
                    let b = src[r];
                    let swap = cmp(self, a, b)?;
                    if swap {
                        dst[k] = b;
                        r += 1;
                    } else {
                        dst[k] = a;
                        l += 1;
                    }
                    k += 1;
                }
                while l < mid {
                    dst[k] = src[l];
                    l += 1;
                    k += 1;
                }
                while r < end {
                    dst[k] = src[r];
                    r += 1;
                    k += 1;
                }
                i = end;
            }
            std::mem::swap(&mut *src, &mut *dst);
            width = width.saturating_mul(2);
        }
        Ok(src)
    }

    pub(crate) fn merge_sort_default(
        &mut self,
        items: &[Val],
        strings_only: bool,
    ) -> Result<crate::state::BufGuard<'a, Val>, Fault> {
        self.merge_sort_with(
            |this, a, b| {
                if strings_only {
                    let (Val::Str(sa), Val::Str(sb)) = (a, b) else {
                        return Ok(false);
                    };
                    Ok(this.store.str_compare(sa, sb) > 0)
                } else if !this.is_nan(a) && !this.is_nan(b) {
                    Ok(compare_numbers(this.store, a, b) > 0)
                } else {
                    Ok(false)
                }
            },
            items,
        )
    }
}
