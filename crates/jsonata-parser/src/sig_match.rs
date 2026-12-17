//! Signature argument matching and validation.

use jsonata_value::{Store, Val};

use crate::signature::{
    ArgMatch, ArgType, Param, ParamKind, Signature, ValidatedArg, ValidationCode, ValidationError,
    symbol_bit,
};

impl Signature {
    /// Matches argument type symbols against the signature, returning the run
    /// of argument indexes matched by each parameter.
    pub fn match_args(&self, args: &[ArgType]) -> Option<Vec<ArgMatch>> {
        let mut symbols = Vec::with_capacity(args.len());
        for a in args {
            symbols.push(a.code());
        }
        self.match_symbols(&symbols, true)
    }

    fn match_symbols(&self, symbols: &[u8], to_end: bool) -> Option<Vec<ArgMatch>> {
        match_atoms(&self.params, symbols, to_end)
    }

    /// Validates concrete arguments against this signature.
    ///
    /// Arrays may be inspected through `store` for typed-array (`a<...>`)
    /// checks. The returned actions describe how the evaluator should build
    /// the validated argument list.
    pub fn validate(
        &self,
        args: &[Val],
        store: &Store,
        context: Val,
    ) -> Result<Vec<ValidatedArg>, ValidationError> {
        let mut symbols = Vec::with_capacity(args.len());
        for &arg in args {
            symbols.push(ArgType::of(arg).code());
        }
        let Some(matched) = match_atoms(&self.params, &symbols, true) else {
            return Err(self.validation_error_410(args, &symbols));
        };
        let mut actions = Vec::new();
        let mut arg_index = 0usize;
        for (index, param) in self.params.iter().enumerate() {
            let m = matched
                .get(index)
                .copied()
                .unwrap_or(ArgMatch { start: 0, len: 0 });
            if m.len == 0 {
                if param.context {
                    let context_type = ArgType::of(context);
                    let ok = param.context_always || param.context_accepts.contains(context_type);
                    if ok {
                        actions.push(ValidatedArg::Context);
                    } else {
                        return Err(ValidationError {
                            code: ValidationCode::T0411,
                            index: arg_index.saturating_add(1),
                            value: Some(context),
                            expected_type: None,
                            subtype: None,
                        });
                    }
                } else {
                    actions.push(ValidatedArg::Pass(arg_index));
                    arg_index = arg_index.saturating_add(1);
                }
                continue;
            }
            let run_indices = m.start..m.start.saturating_add(m.len);
            let run_symbols = symbols.get(run_indices).unwrap_or(&[]);
            let matched_run = run_symbols;
            for &single in matched_run {
                let arg = args.get(arg_index).copied().unwrap_or(Val::Undef);
                if param.kind == ParamKind::Array {
                    if single == b'm' {
                        actions.push(ValidatedArg::Undefined);
                        arg_index = arg_index.saturating_add(1);
                        continue;
                    }
                    let mut array_ok = true;
                    if let Some(subtype) = param.subtype.as_deref() {
                        if single != b'a' && matched_run != subtype {
                            array_ok = false;
                        } else if single == b'a'
                            && let Val::Arr(id) = arg
                        {
                            let items = store.arr_vals(id);
                            if let Some(&first) = items.first() {
                                let item_type = ArgType::of(first);
                                let want = subtype.first().copied().unwrap_or(0);
                                if item_type.code() != want {
                                    array_ok = false;
                                } else {
                                    for &item in items.iter().skip(1) {
                                        if ArgType::of(item).code() != item_type.code() {
                                            array_ok = false;
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if !array_ok {
                        let subtype = param.subtype.clone().unwrap_or_default();
                        return Err(ValidationError {
                            code: ValidationCode::T0412,
                            index: arg_index.saturating_add(1),
                            value: Some(arg),
                            expected_type: array_type_name(&subtype),
                            subtype: Some(subtype),
                        });
                    }
                    if single != b'a' {
                        actions.push(ValidatedArg::WrapArray(arg_index));
                    } else {
                        actions.push(ValidatedArg::Pass(arg_index));
                    }
                    arg_index = arg_index.saturating_add(1);
                } else {
                    actions.push(ValidatedArg::Pass(arg_index));
                    arg_index = arg_index.saturating_add(1);
                }
            }
        }
        Ok(actions)
    }

    fn validation_error_410(&self, args: &[Val], symbols: &[u8]) -> ValidationError {
        let mut low = 0usize;
        let mut high = self.params.len();
        while low < high {
            let middle = (low.saturating_add(high)) / 2;
            let prefix = self.params.get(..middle.saturating_add(1)).unwrap_or(&[]);
            if match_atoms(prefix, symbols, false).is_none() {
                high = middle;
            } else {
                low = middle.saturating_add(1);
            }
        }
        let good_to = if low == 0 {
            0
        } else {
            let prefix = self.params.get(..low).unwrap_or(&[]);
            match_atoms(prefix, symbols, false)
                .map(|m| m.iter().map(|x| x.len).sum::<usize>())
                .unwrap_or(0)
        };
        ValidationError {
            code: ValidationCode::T0410,
            index: good_to.saturating_add(1),
            value: args.get(good_to).copied().or(Some(Val::Undef)),
            expected_type: None,
            subtype: None,
        }
    }
}

fn array_type_name(subtype: &[u8]) -> Option<&'static str> {
    match subtype {
        b"a" => Some("arrays"),
        b"b" => Some("booleans"),
        b"f" => Some("functions"),
        b"n" => Some("numbers"),
        b"o" => Some("objects"),
        b"s" => Some("strings"),
        _ => None,
    }
}

fn match_atoms(atoms: &[Param], symbols: &[u8], to_end: bool) -> Option<Vec<ArgMatch>> {
    if let Some(matched) = take_runs(atoms, symbols, to_end, None) {
        return Some(matched);
    }
    let fits = fit_table(atoms, symbols, to_end);
    if fits.first().and_then(|row| row.first()).copied() == Some(1) {
        take_runs(atoms, symbols, to_end, Some(&fits))
    } else {
        None
    }
}

fn accepts(param: &Param, symbols: &[u8], position: usize) -> bool {
    let Some(&c) = symbols.get(position) else {
        return false;
    };
    param.accepts.bits() & symbol_bit(c) != 0
}

fn take_runs(
    atoms: &[Param],
    symbols: &[u8],
    to_end: bool,
    fits: Option<&[Vec<u8>]>,
) -> Option<Vec<ArgMatch>> {
    let mut matched = Vec::with_capacity(atoms.len());
    let mut start = 0usize;
    for (i, atom) in atoms.iter().enumerate() {
        let mut longest = start;
        let max = if atom.many { usize::MAX } else { 1 };
        while longest.saturating_sub(start) < max && accepts(atom, symbols, longest) {
            longest += 1;
        }
        if longest.saturating_sub(start) < usize::from(atom.min) {
            return None;
        }
        let mut end = if atom.lazy {
            start.saturating_add(usize::from(atom.min))
        } else {
            longest
        };
        if let Some(table) = fits {
            let next_row = table.get(i.saturating_add(1));
            loop {
                let fits_here = next_row.and_then(|row| row.get(end)).copied().unwrap_or(0) != 0;
                if fits_here {
                    break;
                }
                if atom.lazy {
                    end = end.saturating_add(1);
                } else if end <= start {
                    return None;
                } else {
                    end -= 1;
                }
                if end > symbols.len() {
                    return None;
                }
            }
        }
        matched.push(ArgMatch {
            start,
            len: end.saturating_sub(start),
        });
        start = end;
    }
    if to_end && start != symbols.len() {
        None
    } else {
        Some(matched)
    }
}

fn fit_table(atoms: &[Param], symbols: &[u8], to_end: bool) -> Vec<Vec<u8>> {
    let len = symbols.len();
    let mut fits = vec![vec![0u8; len.saturating_add(1)]; atoms.len().saturating_add(1)];
    if let Some(last) = fits.last_mut() {
        for (p, cell) in last.iter_mut().enumerate() {
            *cell = if !to_end || p == len { 1 } else { 0 };
        }
    }
    for i in (0..atoms.len()).rev() {
        let atom = &atoms[i];
        let mut run = 0usize;
        let mut next_fit = len.saturating_add(1);
        let mut next_fit_after;
        let mut row = vec![0u8; len.saturating_add(1)];
        for p in (0..=len).rev() {
            next_fit_after = next_fit;
            if fits
                .get(i.saturating_add(1))
                .and_then(|r| r.get(p))
                .copied()
                == Some(1)
            {
                next_fit = p;
            }
            run = if accepts(atom, symbols, p) {
                run.saturating_add(1)
            } else {
                0
            };
            let cap = if atom.many { run } else { run.min(1) };
            let limit = p.saturating_add(cap);
            let fit_at = if atom.min == 0 {
                next_fit
            } else {
                next_fit_after
            };
            if let Some(cell) = row.get_mut(p) {
                *cell = if fit_at <= limit { 1 } else { 0 };
            }
        }
        if let Some(slot) = fits.get_mut(i) {
            *slot = row;
        }
    }
    fits
}
