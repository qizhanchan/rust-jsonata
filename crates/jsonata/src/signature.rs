//! Function signature argument validation.

use jsonata_parser::{Param, ParamKind, Signature};
use jsonata_value::{ArrFlags, Val};

use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

const INLINE_ARGS: usize = 6;

/// Validated argument list kept inline for the common small call.
pub(crate) struct ValidatedArgs {
    inline: [Val; INLINE_ARGS],
    len: usize,
    heap: Vec<Val>,
}

impl Default for ValidatedArgs {
    fn default() -> Self {
        Self {
            inline: [Val::Undef; INLINE_ARGS],
            len: 0,
            heap: Vec::new(),
        }
    }
}

impl ValidatedArgs {
    fn push_arg(&mut self, value: Val) {
        if self.len < INLINE_ARGS {
            if let Some(slot) = self.inline.get_mut(self.len) {
                *slot = value;
            }
            self.len += 1;
            return;
        }
        if self.heap.is_empty() {
            self.heap.extend_from_slice(&self.inline);
        }
        self.heap.push(value);
        self.len += 1;
    }

    pub(crate) fn as_slice(&self) -> &[Val] {
        if self.heap.is_empty() {
            self.inline.get(..self.len).unwrap_or(&[])
        } else {
            &self.heap
        }
    }
}

impl Interp<'_> {
    // ---- signature matching ------------------------------------------------

    pub(crate) fn validate_args_into(
        &mut self,
        sig: &Signature,
        args: &[Val],
        context: Val,
        out: &mut Option<ValidatedArgs>,
    ) -> Result<(), Fault> {
        let mut raw_ctx = context;
        if let Val::Arr(id) = raw_ctx
            && self
                .store
                .arr_flags_at(id)
                .contains(ArrFlags::OUTER_WRAPPER)
            && self.store.arr_len_at(id) > 0
        {
            raw_ctx = self.store.arr_at_id(id, 0);
        }
        let ctx_sym = self.symbol_byte(raw_ctx);
        let n_args = args.len();
        let params = sig.params();
        let mut symbols_small = [0u8; 16];
        let symbols_heap: Vec<u8>;
        let symbols: &[u8] = if n_args <= symbols_small.len() {
            for (i, &arg) in args.iter().enumerate() {
                symbols_small[i] = self.symbol_byte(arg);
            }
            &symbols_small[..n_args]
        } else {
            symbols_heap = (0..n_args).map(|i| self.symbol_byte(args[i])).collect();
            &symbols_heap
        };
        let mut matched_small = [(0usize, 0usize); 8];
        let mut matched_heap: Vec<(usize, usize)> = Vec::new();
        let mlen = params.len();
        let matched_vec: &[(usize, usize)] = if mlen <= matched_small.len() {
            if !match_atoms(params, symbols, true, &mut matched_small[..mlen]) {
                let good_to = self.validation_good_to(params, symbols, mlen);
                let index = (good_to + 1) as u32;
                let mut e = Fault::new(ErrorCode::T0410);
                e.index = Some(index);
                if let Some(&v) = args.get(good_to) {
                    e.value = self.to_error_value(v);
                }
                return Err(e);
            }
            &matched_small[..mlen]
        } else {
            matched_heap.resize(mlen, (0, 0));
            if !match_atoms_generic(params, symbols, true, &mut matched_heap) {
                let good_to = self.validation_good_to(params, symbols, mlen);
                let index = (good_to + 1) as u32;
                let mut e = Fault::new(ErrorCode::T0410);
                e.index = Some(index);
                if let Some(&v) = args.get(good_to) {
                    e.value = self.to_error_value(v);
                }
                return Err(e);
            }
            &matched_heap
        };

        let passthrough = params.iter().enumerate().all(|(pi, param)| {
            let (start, end) = matched_vec.get(pi).copied().unwrap_or((0, 0));
            end > start && param.kind != ParamKind::Array
        });
        if passthrough {
            return Ok(());
        }
        let out = out.get_or_insert_with(ValidatedArgs::default);
        let mut arg_index = 0usize;
        for (pi, param) in params.iter().enumerate() {
            let (start, end) = matched_vec.get(pi).copied().unwrap_or((0, 0));
            if end == start {
                if param.context {
                    let ok = param.context_always
                        || (param.context_accepts.bits() & symbol_bit_u8(ctx_sym)) != 0;
                    if ok {
                        out.push_arg(raw_ctx);
                    } else {
                        let mut e = Fault::new(ErrorCode::T0411);
                        e.index = Some((arg_index + 1) as u32);
                        e.value = self.to_error_value(raw_ctx);
                        return Err(e);
                    }
                } else {
                    let av = args.get(arg_index).copied().unwrap_or(Val::Undef);
                    out.push_arg(av);
                    arg_index += 1;
                }
                continue;
            }
            let run_symbols = symbols.get(start..end).unwrap_or(&[]);
            for &single in run_symbols {
                let arg = args.get(arg_index).copied().unwrap_or(Val::Undef);
                if param.kind == ParamKind::Array {
                    let value = self.validate_array_arg(
                        param,
                        single,
                        run_symbols,
                        arg,
                        (arg_index + 1) as u32,
                    )?;
                    out.push_arg(value);
                    arg_index += 1;
                } else {
                    out.push_arg(arg);
                    arg_index += 1;
                }
            }
        }
        Ok(())
    }

    fn validate_array_arg(
        &mut self,
        param: &Param,
        single: u8,
        run_symbols: &[u8],
        arg: Val,
        index: u32,
    ) -> Result<Val, Fault> {
        if single == b'm' {
            return Ok(Val::Undef);
        }
        let mut array_ok = true;
        if let Some(subtype) = param.subtype.as_deref() {
            if single != b'a' && run_symbols != subtype {
                array_ok = false;
            } else if single == b'a'
                && let Val::Arr(id) = arg
            {
                let items = self.store.arr_vals(id);
                if let Some(&first) = items.first() {
                    let item_type = self.symbol_byte(first);
                    let want = subtype.first().copied().unwrap_or(0);
                    if item_type != want
                        || items.iter().any(|&it| self.symbol_byte(it) != item_type)
                    {
                        array_ok = false;
                    }
                }
            }
        }
        if !array_ok {
            let subtype = param.subtype.as_deref().unwrap_or(&[]);
            let mut e = Fault::new(ErrorCode::T0412);
            e.index = Some(index);
            e.value = self.to_error_value(arg);
            if let Some(name) = array_type_name(subtype) {
                e = e.with_type(name);
            }
            return Err(e);
        }
        if single != b'a' {
            let one = [arg];
            self.put_arr(&one, ArrFlags::EMPTY)
        } else {
            Ok(arg)
        }
    }

    fn validation_good_to(&self, params: &[Param], symbols: &[u8], mlen: usize) -> usize {
        let mut low = 0usize;
        let mut high = mlen;
        while low < high {
            let middle = (low + high) / 2;
            let prefix = params.get(..middle + 1).unwrap_or(&[]);
            if match_atoms_prefix(prefix, symbols).is_none() {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        if low == 0 {
            return 0;
        }
        let prefix = params.get(..low).unwrap_or(&[]);
        match_atoms_prefix(prefix, symbols)
            .map(|m| m.iter().map(|(s, e)| e.saturating_sub(*s)).sum())
            .unwrap_or(0)
    }

    fn symbol_byte(&self, v: Val) -> u8 {
        match v {
            Val::Undef => b'm',
            Val::Null => b'l',
            Val::Bool(_) => b'b',
            Val::Str(_) => b's',
            Val::Int(_) | Val::Num(_) | Val::Big(_) => b'n',
            Val::Arr(_) => b'a',
            Val::Obj(_) => b'o',
            Val::Func(_) => {
                if self.is_moment(v) {
                    b'o'
                } else {
                    b'f'
                }
            }
        }
    }
}

pub(crate) fn transform_signature() -> Option<&'static Signature> {
    use std::sync::OnceLock;
    static SIG: OnceLock<Option<Signature>> = OnceLock::new();
    SIG.get_or_init(|| jsonata_parser::parse_signature(b"<(oa):o>").ok())
        .as_ref()
}

fn symbol_bit_u8(c: u8) -> u32 {
    if c.is_ascii_lowercase() {
        1u32 << u32::from(c - b'a')
    } else {
        0
    }
}

fn accepts(param: &Param, symbols: &[u8], pos: usize) -> bool {
    let Some(&c) = symbols.get(pos) else {
        return false;
    };
    param.accepts.bits() & symbol_bit_u8(c) != 0
}

fn take_runs(
    params: &[Param],
    symbols: &[u8],
    to_end: bool,
    fits: Option<&[u8]>,
    cols: usize,
    out: &mut [(usize, usize)],
) -> bool {
    let mut start = 0usize;
    for (i, param) in params.iter().enumerate() {
        let mut longest = start;
        let max = if param.many { usize::MAX } else { 1 };
        while longest.saturating_sub(start) < max && accepts(param, symbols, longest) {
            longest += 1;
        }
        if longest.saturating_sub(start) < usize::from(param.min) {
            return false;
        }
        let mut end = if param.lazy {
            start + usize::from(param.min)
        } else {
            longest
        };
        if let Some(table) = fits {
            let next_row = (i + 1) * cols;
            loop {
                let ok =
                    end <= symbols.len() && table.get(next_row + end).copied().unwrap_or(0) != 0;
                if ok {
                    break;
                }
                if param.lazy {
                    end += 1;
                    if end > longest {
                        return false;
                    }
                } else {
                    if end <= start + usize::from(param.min) {
                        return false;
                    }
                    end -= 1;
                }
            }
        }
        if let Some(cell) = out.get_mut(i) {
            *cell = (start, end);
        }
        start = end;
    }
    if to_end && start != symbols.len() {
        return false;
    }
    true
}

fn match_atoms(params: &[Param], symbols: &[u8], to_end: bool, out: &mut [(usize, usize)]) -> bool {
    if take_runs(params, symbols, to_end, None, 0, out) {
        return true;
    }
    let na = params.len();
    let n = symbols.len();
    let cols = n + 1;
    let need = (na + 1).saturating_mul(cols);
    if need <= 512 {
        let mut table = [0u8; 512];
        fill_fits(params, symbols, to_end, &mut table[..need], cols);
        if table.first().copied().unwrap_or(0) == 0 {
            return false;
        }
        take_runs(params, symbols, to_end, Some(&table[..need]), cols, out)
    } else {
        let mut table = vec![0u8; need];
        fill_fits(params, symbols, to_end, &mut table, cols);
        if table.first().copied().unwrap_or(0) == 0 {
            return false;
        }
        take_runs(params, symbols, to_end, Some(&table), cols, out)
    }
}

fn fill_fits(params: &[Param], symbols: &[u8], to_end: bool, fits: &mut [u8], cols: usize) {
    let na = params.len();
    let n = symbols.len();
    for p in 0..=n {
        if (!to_end || p == n)
            && let Some(cell) = fits.get_mut(na * cols + p)
        {
            *cell = 1;
        }
    }
    for i in (0..na).rev() {
        let param = &params[i];
        let mut run = 0usize;
        let mut next_fit = n + 1;
        let mut next_fit_after;
        for p in (0..=n).rev() {
            next_fit_after = next_fit;
            if fits.get((i + 1) * cols + p).copied().unwrap_or(0) != 0 {
                next_fit = p;
            }
            run = if accepts(param, symbols, p) {
                run.saturating_add(1)
            } else {
                0
            };
            let cap = if param.many { run } else { run.min(1) };
            let limit = p.saturating_add(cap);
            let bound = if param.min == 0 {
                next_fit
            } else {
                next_fit_after
            };
            if bound <= limit
                && let Some(cell) = fits.get_mut(i * cols + p)
            {
                *cell = 1;
            }
        }
    }
}

fn match_atoms_prefix(params: &[Param], symbols: &[u8]) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![(0usize, 0usize); params.len()];
    if take_runs(params, symbols, false, None, 0, &mut out) {
        return Some(out);
    }
    let na = params.len();
    let n = symbols.len();
    let cols = n + 1;
    let mut fits = vec![0u8; (na + 1) * cols];
    fill_fits(params, symbols, false, &mut fits, cols);
    if fits.first().copied().unwrap_or(0) == 0 {
        return None;
    }
    if take_runs(params, symbols, false, Some(&fits), cols, &mut out) {
        Some(out)
    } else {
        None
    }
}

fn match_atoms_generic(
    params: &[Param],
    symbols: &[u8],
    to_end: bool,
    out: &mut [(usize, usize)],
) -> bool {
    let na = params.len();
    let n = symbols.len();
    let cols = n + 1;
    let mut fits = vec![0u8; (na + 1) * cols];
    fill_fits(params, symbols, to_end, &mut fits, cols);
    if fits.first().copied().unwrap_or(0) == 0 {
        return false;
    }
    take_runs(params, symbols, to_end, Some(&fits), cols, out)
}

fn array_type_name(subtype: &[u8]) -> Option<&'static str> {
    match subtype.first().copied() {
        Some(b'a') => Some("arrays"),
        Some(b'b') => Some("booleans"),
        Some(b'f') => Some("functions"),
        Some(b'n') => Some("numbers"),
        Some(b'o') => Some("objects"),
        Some(b's') => Some("strings"),
        _ => None,
    }
}
