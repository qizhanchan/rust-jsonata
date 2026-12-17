//! Bytecode interpreter and search loop.

use memchr::{memchr, memchr2, memchr3};

use crate::budget::Budget;
use crate::compile::{Compiled, Op};
use crate::error::Error;
use crate::meta::class_matches;
use crate::scratch::{ALT_TRIED, Call, Frame, NO_MEMO_BIT, Scratch};
use crate::utf8;

const UNSET: usize = usize::MAX;

fn restore_trail(sc: &mut Scratch, n: usize) {
    let target = n.min(sc.trail_old.len());
    while sc.trail_old.len() > target {
        let old = sc.trail_old.pop();
        let slot = sc.trail_slot.pop();
        if let (Some(old), Some(slot)) = (old, slot)
            && let Some(reg) = sc.regs.get_mut(slot as usize)
        {
            *reg = old;
        }
    }
}

fn set_reg(sc: &mut Scratch, slot: usize, value: usize) {
    let Some(&old) = sc.regs.get(slot) else {
        return;
    };
    let Ok(slot32) = u32::try_from(slot) else {
        return;
    };
    sc.trail_slot.push(slot32);
    sc.trail_old.push(old);
    if let Some(reg) = sc.regs.get_mut(slot) {
        *reg = value;
    }
}

fn set_memo_bit(sc: &mut Scratch, bit: usize) {
    let idx = bit >> 3;
    let Some(byte) = sc.memo.get_mut(idx) else {
        return;
    };
    if *byte == 0 {
        sc.memo_touched.push(idx);
    }
    *byte |= 1u8 << (bit & 7);
}

fn compare_bytes(text: &[u8], pos: usize, cap: &[u8], budget: &mut Budget) -> Result<bool, Error> {
    match pos.checked_add(cap.len()) {
        Some(e) if e <= text.len() => {}
        _ => return Ok(false),
    }
    for i in 0..cap.len() {
        budget.charge_one()?;
        let a = text.get(pos + i).copied();
        let b = cap.get(i).copied();
        if a != b {
            return Ok(false);
        }
    }
    Ok(true)
}

fn backref_match(
    re: &Compiled,
    text: &[u8],
    pos: usize,
    g: usize,
    backward: bool,
    sc: &Scratch,
    budget: &mut Budget,
) -> Result<Option<usize>, Error> {
    if g == 0 || g > re.ngroups {
        return Ok(Some(pos));
    }
    let slot = match (g - 1).checked_mul(2) {
        Some(s) => s,
        None => return Ok(Some(pos)),
    };
    let s = sc.regs.get(slot).copied().unwrap_or(UNSET);
    let e = sc.regs.get(slot + 1).copied().unwrap_or(UNSET);
    if s == UNSET || e == UNSET || e < s || e > text.len() {
        return Ok(Some(pos));
    }
    let cap = match text.get(s..e) {
        Some(c) => c,
        None => return Ok(Some(pos)),
    };
    if cap.is_empty() {
        return Ok(Some(pos));
    }
    if !re.flags.icase {
        if backward {
            let Some(start) = pos.checked_sub(cap.len()) else {
                return Ok(None);
            };
            if !compare_bytes(text, start, cap, budget)? {
                return Ok(None);
            }
            return Ok(Some(start));
        }
        if !compare_bytes(text, pos, cap, budget)? {
            return Ok(None);
        }
        return Ok(Some(pos + cap.len()));
    }
    let mut cap_count = 0usize;
    let mut ci = 0usize;
    while ci < cap.len() {
        let (_, sz) = utf8::decode(cap, ci);
        let sz = if sz == 0 { 1 } else { sz };
        ci += sz;
        cap_count += 1;
    }
    budget.charge(cap.len() as u64)?;
    if backward {
        let mut start = pos;
        for _ in 0..cap_count {
            if start == 0 {
                return Ok(None);
            }
            let (_, sz) = utf8::decode_back(text, start);
            let sz = if sz == 0 { 1 } else { sz };
            start = start.saturating_sub(sz);
        }
        let mut ci = 0usize;
        let mut ti = start;
        for _ in 0..cap_count {
            let (cr, csz) = utf8::decode(cap, ci);
            let (tr, tsz) = utf8::decode(text, ti);
            let csz = if csz == 0 { 1 } else { csz };
            let tsz = if tsz == 0 { 1 } else { tsz };
            budget.charge_one()?;
            if !utf8::fold_eq(cr, tr, re.flags.unicode) {
                return Ok(None);
            }
            ci += csz;
            ti += tsz;
        }
        if ti != pos {
            return Ok(None);
        }
        return Ok(Some(start));
    }
    let mut ti = pos;
    let mut ci = 0usize;
    for _ in 0..cap_count {
        if ti >= text.len() {
            return Ok(None);
        }
        let (cr, csz) = utf8::decode(cap, ci);
        let (tr, tsz) = utf8::decode(text, ti);
        let csz = if csz == 0 { 1 } else { csz };
        let tsz = if tsz == 0 { 1 } else { tsz };
        budget.charge_one()?;
        if !utf8::fold_eq(cr, tr, re.flags.unicode) {
            return Ok(None);
        }
        ci += csz;
        ti += tsz;
    }
    Ok(Some(ti))
}

fn assert_holds(re: &Compiled, kind: u8, text: &[u8], pos: usize) -> bool {
    match kind {
        0 => {
            if pos == 0 {
                return true;
            }
            if !re.flags.multiline {
                return false;
            }
            let (ch, _) = utf8::decode_back(text, pos);
            utf8::is_line_term(ch)
        }
        1 => {
            if pos >= text.len() {
                return true;
            }
            if !re.flags.multiline {
                return false;
            }
            let (ch, _) = utf8::decode(text, pos);
            utf8::is_line_term(ch)
        }
        2 | 3 => {
            let before = if pos > 0 {
                let (ch, _) = utf8::decode_back(text, pos);
                utf8::is_word_rune(ch, re.flags.icase, re.flags.unicode)
            } else {
                false
            };
            let after = if pos < text.len() {
                let (ch, _) = utf8::decode(text, pos);
                utf8::is_word_rune(ch, re.flags.icase, re.flags.unicode)
            } else {
                false
            };
            if kind == 2 {
                before != after
            } else {
                before == after
            }
        }
        _ => false,
    }
}

fn prepare(re: &Compiled, text_len: usize, sc: &mut Scratch) {
    sc.regs.clear();
    sc.regs.resize(re.num_regs, 0);
    sc.trail_slot.clear();
    sc.trail_old.clear();
    sc.frames.clear();
    sc.calls.clear();
    for &idx in &sc.memo_touched {
        if let Some(byte) = sc.memo.get_mut(idx) {
            *byte = 0;
        }
    }
    sc.memo_touched.clear();
    sc.memo_active = false;
    // Soundness: a memo bit records that the split at (pc, position) has no
    // successful continuation. It is only enabled when future behaviour is a
    // function of (pc, position) alone: the pattern is known to have no
    // backreference and no lookaround (see compile.rs). Captures are
    // write-only otherwise and only affect the reported spans, never control
    // flow; a failed state, if revisited, must fail again regardless of
    // captures. All loop slots are local progress markers: LoopSave writes a
    // slot immediately before the copy's child and LoopCheck reads it at the
    // end of that same copy, so an old value cannot leak into a revisited
    // state, and bounded quantifiers carry no counter registers (nested
    // unrolling is stateless). Only failures are memoised, never successes,
    // so successful matches always recompute and report exact captures.
    if re.use_memo
        && re.num_splits > 0
        && let Some(stride) = text_len.checked_add(1)
    {
        let Some(bits) = (re.num_splits as u64).checked_mul(stride as u64) else {
            return;
        };
        if bits == 0 || bits > (1u64 << 29) {
            return;
        }
        let need = bits.div_ceil(8) as usize;
        if need > sc.memo.len() {
            sc.memo.resize(need, 0);
        } else if need < sc.memo.len() {
            sc.memo.truncate(need);
        }
        sc.memo_stride = stride;
        sc.memo_active = true;
    }
}

fn run_attempt(
    re: &Compiled,
    text: &[u8],
    start: usize,
    sc: &mut Scratch,
    budget: &mut Budget,
) -> Result<bool, Error> {
    budget.charge(re.num_regs as u64)?;
    let caps = re.ngroups.saturating_mul(2);
    for (i, reg) in sc.regs.iter_mut().enumerate() {
        *reg = if i < caps { UNSET } else { 0 };
    }
    sc.trail_slot.clear();
    sc.trail_old.clear();
    sc.frames.clear();
    sc.calls.clear();
    sc.calls.push(Call {
        pc: 0,
        pos: start,
        frame_base: 0,
        trail_base: 0,
        backward: false,
        neg: false,
    });
    let mut pc = 0usize;
    let mut pos = start;
    let mut backward = false;
    let text_len = text.len();
    let memo_active = sc.memo_active;
    let stride = sc.memo_stride;
    loop {
        loop {
            budget.charge_one()?;
            let inst = match re.code.get(pc).copied() {
                Some(inst) => inst,
                None => return Err(Error::syntax(0, "internal: bad instruction")),
            };
            match inst.op {
                Op::Accept => {
                    if sc.calls.len() > 1 {
                        let last = sc.calls.len() - 1;
                        let child = match sc.calls.get(last).copied() {
                            Some(c) => c,
                            None => return Err(Error::syntax(0, "internal: call stack")),
                        };
                        sc.calls.truncate(last);
                        if sc.frames.len() > child.frame_base {
                            sc.frames.truncate(child.frame_base);
                        }
                        let pidx = sc.calls.len().saturating_sub(1);
                        let parent = match sc.calls.get(pidx).copied() {
                            Some(p) => p,
                            None => return Err(Error::syntax(0, "internal: call stack")),
                        };
                        pc = parent.pc as usize;
                        pos = parent.pos;
                        backward = parent.backward;
                        if child.neg {
                            restore_trail(sc, child.trail_base);
                            break;
                        }
                    } else {
                        budget.charge(re.ngroups as u64)?;
                        sc.matched = true;
                        sc.match_start = start;
                        sc.match_end = pos;
                        sc.ngroups = re.ngroups;
                        return Ok(true);
                    }
                }
                Op::Char => {
                    let (ch, sz) = if backward {
                        if pos == 0 {
                            break;
                        }
                        utf8::decode_back(text, pos)
                    } else {
                        if pos >= text_len {
                            break;
                        }
                        utf8::decode(text, pos)
                    };
                    let mut ok = ch == inst.r;
                    if !ok && (inst.flags & 1) != 0 {
                        ok = utf8::fold_eq(ch, inst.r, re.flags.unicode);
                    }
                    if !ok {
                        break;
                    }
                    let sz = if sz == 0 { 1 } else { sz };
                    if backward {
                        pos = pos.saturating_sub(sz);
                    } else {
                        pos += sz;
                    }
                    pc += 1;
                }
                Op::Any => {
                    let (ch, sz) = if backward {
                        if pos == 0 {
                            break;
                        }
                        utf8::decode_back(text, pos)
                    } else {
                        if pos >= text_len {
                            break;
                        }
                        utf8::decode(text, pos)
                    };
                    if !utf8::dot_matches(ch, re.flags.dotall) {
                        break;
                    }
                    let sz = if sz == 0 { 1 } else { sz };
                    if backward {
                        pos = pos.saturating_sub(sz);
                    } else {
                        pos += sz;
                    }
                    pc += 1;
                }
                Op::Class => {
                    let (ch, sz) = if backward {
                        if pos == 0 {
                            break;
                        }
                        utf8::decode_back(text, pos)
                    } else {
                        if pos >= text_len {
                            break;
                        }
                        utf8::decode(text, pos)
                    };
                    let cls = match re.classes.get(inst.cls as usize) {
                        Some(c) => c,
                        None => return Err(Error::syntax(0, "internal: bad class")),
                    };
                    if !cls.items.is_empty() {
                        budget.charge(cls.items.len() as u64)?;
                    }
                    if !class_matches(&cls.items, cls.neg, ch, re.flags.icase, re.flags.unicode) {
                        break;
                    }
                    let sz = if sz == 0 { 1 } else { sz };
                    if backward {
                        pos = pos.saturating_sub(sz);
                    } else {
                        pos += sz;
                    }
                    pc += 1;
                }
                Op::Split => {
                    let mut memo_bit = NO_MEMO_BIT;
                    if memo_active {
                        let split_idx = re.split_index.get(pc).copied().unwrap_or(u32::MAX);
                        if split_idx != u32::MAX {
                            let bit = (split_idx as usize).wrapping_mul(stride).wrapping_add(pos);
                            let byte_idx = bit >> 3;
                            if let Some(byte) = sc.memo.get(byte_idx)
                                && byte & (1u8 << (bit & 7)) != 0
                            {
                                break;
                            }
                            memo_bit = u32::try_from(bit).unwrap_or(NO_MEMO_BIT);
                        }
                    }
                    sc.frames.push(Frame {
                        pos,
                        trail_len: sc.trail_old.len(),
                        alt_pc: inst.y & !ALT_TRIED,
                        memo_bit,
                    });
                    pc = inst.x as usize;
                }
                Op::Jmp => pc = inst.x as usize,
                Op::SaveStart => {
                    let g = inst.g as usize;
                    if let Some(slot) = g.checked_sub(1).and_then(|x| x.checked_mul(2)) {
                        set_reg(sc, slot, pos);
                    }
                    pc += 1;
                }
                Op::SaveEnd => {
                    let g = inst.g as usize;
                    if let Some(slot) = g
                        .checked_sub(1)
                        .and_then(|x| x.checked_mul(2))
                        .and_then(|x| x.checked_add(1))
                    {
                        set_reg(sc, slot, pos);
                    }
                    pc += 1;
                }
                Op::Clear => {
                    let g = inst.g as usize;
                    if let Some(slot) = g.checked_sub(1).and_then(|x| x.checked_mul(2)) {
                        set_reg(sc, slot, UNSET);
                        set_reg(sc, slot + 1, UNSET);
                    }
                    pc += 1;
                }
                Op::Assert => {
                    if assert_holds(re, inst.flags, text, pos) {
                        pc += 1;
                    } else {
                        break;
                    }
                }
                Op::Backref => {
                    match backref_match(re, text, pos, inst.g as usize, backward, sc, budget)? {
                        Some(np) => {
                            pos = np;
                            pc += 1;
                        }
                        None => break,
                    }
                }
                Op::LoopSave => {
                    set_reg(sc, inst.x as usize, pos);
                    pc += 1;
                }
                Op::LoopCheck => {
                    let slot = inst.x as usize;
                    if sc.regs.get(slot).copied() == Some(pos) {
                        break;
                    } else {
                        pc = inst.y as usize;
                    }
                }

                Op::Look => {
                    if let Some(parent) = sc.calls.last_mut() {
                        parent.pc = inst.y;
                        parent.pos = pos;
                    }
                    let child_backward = (inst.flags & 2) != 0;
                    let child_neg = (inst.flags & 1) != 0;
                    sc.calls.push(Call {
                        pc: inst.x,
                        pos,
                        frame_base: sc.frames.len(),
                        trail_base: sc.trail_old.len(),
                        backward: child_backward,
                        neg: child_neg,
                    });
                    backward = child_backward;
                    pc = inst.x as usize;
                }
            }
        }
        // Backtrack.
        let mut resumed = false;
        while !resumed {
            let Some(top) = sc.calls.last().copied() else {
                return Ok(false);
            };
            let cbase = top.frame_base;
            if sc.frames.len() > cbase {
                let fi = sc.frames.len() - 1;
                let f = match sc.frames.get(fi).copied() {
                    Some(f) => f,
                    None => return Err(Error::syntax(0, "internal: frame stack")),
                };
                let alt_pc = f.alt_pc & !ALT_TRIED;
                if f.alt_pc & ALT_TRIED == 0 {
                    restore_trail(sc, f.trail_len);
                    if let Some(frame) = sc.frames.get_mut(fi) {
                        frame.alt_pc = alt_pc | ALT_TRIED;
                    }
                    pc = alt_pc as usize;
                    pos = f.pos;
                    resumed = true;
                } else {
                    restore_trail(sc, f.trail_len);
                    if f.memo_bit != NO_MEMO_BIT {
                        set_memo_bit(sc, f.memo_bit as usize);
                    }
                    sc.frames.truncate(fi);
                }
            } else {
                if sc.calls.len() == 1 {
                    return Ok(false);
                }
                let last = sc.calls.len() - 1;
                let child = match sc.calls.get(last).copied() {
                    Some(c) => c,
                    None => return Err(Error::syntax(0, "internal: call stack")),
                };
                sc.calls.truncate(last);
                if sc.frames.len() > child.frame_base {
                    sc.frames.truncate(child.frame_base);
                }
                restore_trail(sc, child.trail_base);
                let pidx = sc.calls.len().saturating_sub(1);
                let parent = match sc.calls.get(pidx).copied() {
                    Some(p) => p,
                    None => return Err(Error::syntax(0, "internal: call stack")),
                };
                pc = parent.pc as usize;
                pos = parent.pos;
                backward = parent.backward;
                if child.neg {
                    resumed = true;
                }
            }
        }
    }
}

fn next_prefix_match(
    text: &[u8],
    prefix: &[u8],
    fail: &[usize],
    state_i: &mut usize,
    state_k: &mut usize,
    budget: &mut Budget,
) -> Result<Option<usize>, Error> {
    let m = prefix.len();
    if m == 0 {
        return Ok(None);
    }
    let first = prefix.first().copied().unwrap_or_default();
    loop {
        if *state_i >= text.len() {
            return Ok(None);
        }
        if *state_k == 0 {
            let hay = match text.get(*state_i..) {
                Some(h) => h,
                None => return Ok(None),
            };
            let Some(offset) = memchr(first, hay) else {
                let skipped = text.len() - *state_i;
                budget.charge(skipped as u64)?;
                *state_i = text.len();
                return Ok(None);
            };
            if offset > 0 {
                budget.charge(offset as u64)?;
                *state_i += offset;
            }
            budget.charge_one()?;
            *state_i += 1;
            *state_k = 1;
            if *state_k == m {
                let idx = *state_i - m;
                *state_k = fail.get(m - 1).copied().unwrap_or(0);
                return Ok(Some(idx));
            }
            continue;
        }
        budget.charge_one()?;
        let c = match text.get(*state_i).copied() {
            Some(c) => c,
            None => return Ok(None),
        };
        *state_i += 1;
        while *state_k > 0 && c != prefix.get(*state_k).copied().unwrap_or_default() {
            *state_k = fail.get(*state_k - 1).copied().unwrap_or(0);
        }
        if c == prefix.get(*state_k).copied().unwrap_or_default() {
            *state_k += 1;
        }
        if *state_k == m {
            let idx = *state_i - m;
            *state_k = fail.get(m - 1).copied().unwrap_or(0);
            return Ok(Some(idx));
        }
    }
}

fn next_allowed_byte(
    re: &Compiled,
    text: &[u8],
    pos: usize,
    budget: &mut Budget,
) -> Result<Option<usize>, Error> {
    if pos >= text.len() {
        return Ok(None);
    }
    let hay = match text.get(pos..) {
        Some(h) => h,
        None => return Ok(None),
    };
    let allowed = &re.meta.allowed;
    let found = match allowed.len() {
        0 => None,
        1 => memchr(allowed[0], hay),
        2 => memchr2(allowed[0], allowed[1], hay),
        3 => memchr3(allowed[0], allowed[1], allowed[2], hay),
        _ => {
            let mask = &re.meta.start_bytes;
            let mut i = 0usize;
            loop {
                if i >= hay.len() {
                    return Ok(None);
                }
                let b = hay.get(i).copied().unwrap_or_default();
                if mask.get(usize::from(b)).copied().unwrap_or(0) != 0 {
                    return Ok(Some(pos + i));
                }
                budget.charge_one()?;
                i += 1;
            }
        }
    };
    match found {
        Some(offset) => {
            if offset > 0 {
                budget.charge(offset as u64)?;
            }
            Ok(Some(pos + offset))
        }
        None => {
            budget.charge(hay.len() as u64)?;
            Ok(None)
        }
    }
}

pub(crate) fn find_at(
    re: &Compiled,
    text: &[u8],
    from: usize,
    sc: &mut Scratch,
    budget: &mut Budget,
) -> Result<bool, Error> {
    sc.clear_match();
    sc.ngroups = re.ngroups;
    if from > text.len() {
        return Ok(false);
    }
    // Searches only start on character boundaries. A byte offset inside a
    // multi-byte sequence is rounded forward to the end of that character.
    let from = utf8::ceil_char_boundary(text, from);
    prepare(re, text.len(), sc);
    if re.flags.sticky {
        let ok = run_attempt(re, text, from, sc, budget)?;
        if !ok {
            sc.clear_match();
        }
        return Ok(ok);
    }
    if re.meta.has_prefix {
        let mut state_i = from;
        let mut state_k = 0usize;
        loop {
            let Some(idx) = next_prefix_match(
                text,
                &re.meta.prefix,
                &re.meta.prefix_fail,
                &mut state_i,
                &mut state_k,
                budget,
            )?
            else {
                sc.clear_match();
                return Ok(false);
            };
            if run_attempt(re, text, idx, sc, budget)? {
                return Ok(true);
            }
        }
    }
    if re.meta.use_start_filter {
        let mut pos = from;
        loop {
            let Some(cand) = next_allowed_byte(re, text, pos, budget)? else {
                sc.clear_match();
                return Ok(false);
            };
            let boundary = utf8::ceil_char_boundary(text, cand);
            if boundary != cand {
                budget.charge((boundary - cand) as u64)?;
                pos = boundary;
                continue;
            }
            pos = cand;
            if run_attempt(re, text, pos, sc, budget)? {
                return Ok(true);
            }
            let (_, sz) = utf8::decode(text, pos);
            let sz = if sz == 0 { 1 } else { sz };
            if sz > 1 {
                budget.charge((sz - 1) as u64)?;
            }
            pos = match pos.checked_add(sz) {
                Some(p) => p,
                None => {
                    sc.clear_match();
                    return Ok(false);
                }
            };
        }
    }
    let mut pos = from;
    loop {
        if run_attempt(re, text, pos, sc, budget)? {
            return Ok(true);
        }
        if pos >= text.len() {
            sc.clear_match();
            return Ok(false);
        }
        let (_, sz) = utf8::decode(text, pos);
        let sz = if sz == 0 { 1 } else { sz };
        pos = match pos.checked_add(sz) {
            Some(p) => p,
            None => {
                sc.clear_match();
                return Ok(false);
            }
        };
    }
}
