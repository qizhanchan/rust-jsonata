//! Replacement and splitting built-ins.

use jsonata_value::{ArrFlags, Val, to_f64};

use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;
use crate::util::{bytes_index, decode_wtf8, encode_wtf8, utf16_len};

use super::arg_at;

impl Interp<'_> {
    fn js_parse_int_limited(bytes: &[u8], pos: usize, max_len: usize) -> Option<i64> {
        let end = (pos + max_len).min(bytes.len());
        let mut i = pos;
        while i < end
            && matches!(
                bytes.get(i),
                Some(b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
            )
        {
            i += 1;
        }
        let mut neg = false;
        if i < end {
            match bytes[i] {
                b'-' => {
                    neg = true;
                    i += 1;
                }
                b'+' => i += 1,
                _ => {}
            }
        }
        let start = i;
        let mut v: i64 = 0;
        while i < end && bytes[i].is_ascii_digit() {
            v = v
                .saturating_mul(10)
                .saturating_add(i64::from(bytes[i] - b'0'));
            i += 1;
        }
        if i == start {
            return None;
        }
        Some(if neg { -v } else { v })
    }
    fn expand_replacement_into(
        &mut self,
        repl: &[u8],
        match_obj: Val,
        out: &mut Vec<u8>,
    ) -> Result<(), Fault> {
        let position = 0usize;
        let mut position = position;
        let mut match_bytes_buf = self.tmp_bytes();
        match_bytes_buf.clear();
        if let Some(Val::Str(s)) = self.field_val(match_obj, b"match") {
            match_bytes_buf.extend_from_slice(self.store.bytes(s));
        }
        let match_bytes: &[u8] = &match_bytes_buf;
        let groups_val = self.field_val(match_obj, b"groups").unwrap_or(Val::Undef);
        let mut group_count = 0usize;
        if let Val::Arr(id) = groups_val {
            group_count = self.store.arr_len_at(id);
        }
        let mut index = bytes_index(repl, b"$", position);
        while let Some(idx) = index {
            if position >= repl.len() {
                break;
            }
            self.tick()?;
            let seg = repl.get(position..idx).unwrap_or(&[]);
            self.check_output_room(out.len(), seg.len())?;
            out.extend_from_slice(seg);
            position = idx + 1;
            if position >= repl.len() {
                out.push(b'$');
                break;
            }
            let dollar = repl[position];
            if dollar == b'$' {
                out.push(b'$');
                position += 1;
            } else if dollar == b'0' {
                self.check_output_room(out.len(), match_bytes.len())?;
                out.extend_from_slice(match_bytes);
                position += 1;
            } else {
                let mut max_digits = 1usize;
                if group_count > 0 {
                    let mut n = group_count;
                    while n >= 10 {
                        max_digits += 1;
                        n /= 10;
                    }
                }
                if let Some(mut parsed) = Self::js_parse_int_limited(repl, position, max_digits) {
                    if max_digits > 1
                        && parsed > group_count as i64
                        && let Some(p2) = Self::js_parse_int_limited(repl, position, max_digits - 1)
                    {
                        parsed = p2;
                    }
                    if group_count > 0
                        && parsed >= 1
                        && (parsed as usize) <= group_count
                        && let Val::Arr(id) = groups_val
                    {
                        let gv = self.store.arr_at_id(id, (parsed - 1) as usize);
                        if gv != Val::Undef {
                            if let Val::Str(gs) = gv {
                                self.check_output_room(out.len(), self.store.bytes(gs).len())?;
                                let mut gbuf = self.tmp_bytes();
                                gbuf.clear();
                                gbuf.extend_from_slice(self.store.bytes(gs));
                                out.extend_from_slice(&gbuf);
                            } else {
                                let cs = self.cast_string(gv)?;
                                self.check_output_room(out.len(), self.store.bytes(cs).len())?;
                                let mut gbuf = self.tmp_bytes();
                                gbuf.clear();
                                gbuf.extend_from_slice(self.store.bytes(cs));
                                out.extend_from_slice(&gbuf);
                            }
                        }
                    }
                    let digits = parsed.to_string();
                    position += digits.len();
                } else {
                    out.push(b'$');
                }
            }
            index = bytes_index(repl, b"$", position);
        }
        if position < repl.len() {
            let seg = repl.get(position..).unwrap_or(&[]);
            self.check_output_room(out.len(), seg.len())?;
            out.extend_from_slice(seg);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn replace_append(
        &mut self,
        out: &mut Vec<u8>,
        repl_is_str: bool,
        repl_bytes: &[u8],
        str_pattern: bool,
        replacement: Val,
        match_obj: Val,
        input: Val,
        env: u32,
    ) -> Result<(), Fault> {
        if repl_is_str {
            if str_pattern {
                self.check_output_room(out.len(), repl_bytes.len())?;
                out.extend_from_slice(repl_bytes);
                return Ok(());
            }
            let mut expanded = self.tmp_bytes();
            expanded.clear();
            self.expand_replacement_into(repl_bytes, match_obj, &mut expanded)?;
            self.check_output_room(out.len(), expanded.len())?;
            out.extend_from_slice(&expanded);
            return Ok(());
        }
        let args = [match_obj];
        let root = self.root;
        let res = self.apply(replacement, &args, input, env, root, None, None)?;
        let Val::Str(rs) = res else {
            let mut e = Fault::new(ErrorCode::D3012);
            e.value = self.to_error_value(res);
            return Err(e);
        };
        let mut rbuf = self.tmp_bytes();
        rbuf.clear();
        rbuf.extend_from_slice(self.store.bytes(rs));
        self.check_output_room(out.len(), rbuf.len())?;
        out.extend_from_slice(&rbuf);
        Ok(())
    }

    pub(crate) fn fn_replace(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let str_val = arg_at(args, 0);
        let pattern = arg_at(args, 1);
        let replacement = arg_at(args, 2);
        let limit_val = arg_at(args, 3);
        if str_val == Val::Undef || pattern == Val::Undef {
            return Ok(Val::Undef);
        }
        if let Val::Str(ps) = pattern
            && ps.is_empty()
        {
            let mut e = Fault::new(ErrorCode::D3010);
            e.value = self.to_error_value(pattern);
            e.index = Some(2);
            return Err(e);
        }
        let has_limit = limit_val != Val::Undef;
        let limit = if has_limit {
            let l = to_f64(self.store, limit_val);
            if l < 0.0 {
                let mut e = Fault::new(ErrorCode::D3011);
                e.value = self.to_error_value(limit_val);
                e.index = Some(4);
                return Err(e);
            }
            l
        } else {
            f64::INFINITY
        };
        let Val::Str(str_h) = str_val else {
            return Ok(Val::Undef);
        };
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(str_h));
        let repl_is_str = matches!(replacement, Val::Str(_));
        let mut repl_bytes_buf = self.tmp_bytes();
        repl_bytes_buf.clear();
        if let Val::Str(rs) = replacement {
            repl_bytes_buf.extend_from_slice(self.store.bytes(rs));
        }
        let mut out = self.tmp_bytes();
        out.clear();
        let is_str_pat = matches!(pattern, Val::Str(_));
        if let Val::Str(ps) = pattern {
            let mut pat_buf = self.tmp_bytes();
            pat_buf.clear();
            pat_buf.extend_from_slice(self.store.bytes(ps));
            let pat: &[u8] = &pat_buf;
            let mut position = 0usize;
            let mut count = 0usize;
            let mut idx = bytes_index(&raw, pat, 0);
            while let Some(found) = idx {
                if has_limit && count as f64 >= limit {
                    break;
                }
                self.tick()?;
                let seg_len = found.saturating_sub(position);
                self.check_output_room(out.len(), seg_len)?;
                out.extend_from_slice(raw.get(position..found).unwrap_or(&[]));
                if repl_is_str {
                    self.check_output_room(out.len(), repl_bytes_buf.len())?;
                    out.extend_from_slice(&repl_bytes_buf);
                } else if replacement == Val::Undef {
                    self.check_output_room(out.len(), 9)?;
                    out.extend_from_slice(b"undefined");
                } else {
                    let mh = self.put_bytes(raw.get(found..found + pat.len()).unwrap_or(&[]))?;
                    let start_u = utf16_len(&raw, 0, found);
                    let groups_arr = self.put_arr(&[], ArrFlags::EMPTY)?;
                    let mut b = self.take_builder();
                    self.tuple_set(&mut b, b"match", Val::Str(mh))?;
                    self.tuple_set(&mut b, b"start", Val::Int(start_u as i64))?;
                    self.tuple_set(&mut b, b"groups", groups_arr)?;
                    let mo = self.put_tuple(&b)?;
                    self.replace_append(
                        &mut out,
                        repl_is_str,
                        &repl_bytes_buf,
                        is_str_pat,
                        replacement,
                        mo,
                        input,
                        env,
                    )?;
                }
                position = found + pat.len();
                count += 1;
                idx = bytes_index(&raw, pat, position);
            }
            let rest_len = raw.len().saturating_sub(position);
            self.check_output_room(out.len(), rest_len)?;
            out.extend_from_slice(raw.get(position..).unwrap_or(&[]));
        } else {
            let matches = self.evaluate_matcher(pattern, str_val, input, env)?;
            if matches == Val::Undef {
                self.check_output_room(out.len(), raw.len())?;
                out.extend_from_slice(&raw);
            } else {
                let mut count = 0usize;
                let mut byte_pos = 0usize;
                let mut unit_pos = 0usize;
                let mut matches = matches;
                while matches != Val::Undef && (!has_limit || (count as f64) < limit) {
                    self.tick()?;
                    let Some(start_v) = self.field_val(matches, b"start") else {
                        break;
                    };
                    let start_u = to_f64(self.store, start_v) as i64;
                    let start_u = start_u.max(0) as usize;
                    let before = out.len();
                    cursor_append(&raw, &mut byte_pos, &mut unit_pos, start_u, &mut out);
                    self.check_output_room(before, out.len() - before)?;
                    self.replace_append(
                        &mut out,
                        repl_is_str,
                        &repl_bytes_buf,
                        is_str_pat,
                        replacement,
                        matches,
                        input,
                        env,
                    )?;
                    let end_u = self
                        .field_val(matches, b"end")
                        .map(|v| to_f64(self.store, v) as i64)
                        .unwrap_or(start_u as i64)
                        .max(start_u as i64) as usize;
                    cursor_advance(&raw, &mut byte_pos, &mut unit_pos, end_u);
                    count += 1;
                    let next_v = self.field_val(matches, b"next").unwrap_or(Val::Undef);
                    if next_v == Val::Undef {
                        matches = Val::Undef;
                    } else {
                        matches = self.evaluate_matcher(next_v, str_val, input, env)?;
                    }
                }
                let tail_len = raw.len().saturating_sub(byte_pos);
                self.check_output_room(out.len(), tail_len)?;
                out.extend_from_slice(raw.get(byte_pos..).unwrap_or(&[]));
            }
        }
        self.put_bytes(&out).map(Val::Str)
    }

    pub(crate) fn fn_split(&mut self, args: &[Val], input: Val, env: u32) -> Result<Val, Fault> {
        let str_val = arg_at(args, 0);
        let sep_val = arg_at(args, 1);
        let limit_val = arg_at(args, 2);
        if str_val == Val::Undef || sep_val == Val::Undef {
            return Ok(Val::Undef);
        }
        let has_limit = limit_val != Val::Undef;
        let limit = if has_limit {
            let l = to_f64(self.store, limit_val);
            if l < 0.0 {
                let mut e = Fault::new(ErrorCode::D3020);
                e.value = self.to_error_value(limit_val);
                e.index = Some(3);
                return Err(e);
            }
            l
        } else {
            f64::INFINITY
        };
        let Val::Str(str_h) = str_val else {
            return Ok(Val::Undef);
        };
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(str_h));
        let mut out = self.tmp_vals();
        out.clear();
        if !has_limit || limit > 0.0 {
            if let Val::Str(sep_h) = sep_val {
                let mut sep = self.tmp_bytes();
                sep.clear();
                sep.extend_from_slice(self.store.bytes(sep_h));
                if sep.is_empty() {
                    let mut i = 0usize;
                    let mut count = 0usize;
                    let mut runes = 0usize;
                    while i < raw.len() && (!has_limit || (count as f64) < limit) {
                        if runes & 0x3FF == 0 {
                            self.tick()?;
                        }
                        let (r, sz) = decode_wtf8(&raw, i);
                        let sz = sz.max(1);
                        if r >= 0x10000 {
                            let u = r - 0x10000;
                            let hi = 0xD800 + (u >> 10);
                            let lo = 0xDC00 + (u & 0x3FF);
                            for part in [hi, lo] {
                                if has_limit && count as f64 >= limit {
                                    break;
                                }
                                let mut tmp = [0u8; 4];
                                let mut buf = Vec::new();
                                encode_wtf8(part, &mut buf);
                                let _ = &mut tmp;
                                let h = self.put_bytes(&buf)?;
                                out.push(Val::Str(h));
                                count += 1;
                            }
                        } else {
                            let h = self.put_bytes(raw.get(i..i + sz).unwrap_or(&[]))?;
                            out.push(Val::Str(h));
                            count += 1;
                        }
                        i += sz;
                        runes += 1;
                    }
                } else if raw.is_empty() {
                    out.push(str_val);
                } else {
                    let mut pos = 0usize;
                    let mut pieces = 0usize;
                    let lim = if has_limit {
                        Some(limit as usize)
                    } else {
                        None
                    };
                    loop {
                        if lim.is_some_and(|l| pieces >= l) {
                            break;
                        }
                        if pieces & 0x3FF == 0 {
                            self.tick()?;
                        }
                        match bytes_index(&raw, &sep, pos) {
                            None => {
                                let h = self.put_bytes(raw.get(pos..).unwrap_or(&[]))?;
                                out.push(Val::Str(h));
                                break;
                            }
                            Some(found) => {
                                let h = self.put_bytes(raw.get(pos..found).unwrap_or(&[]))?;
                                out.push(Val::Str(h));
                                pieces += 1;
                                pos = found + sep.len();
                            }
                        }
                    }
                }
            } else {
                let matches = self.evaluate_matcher(sep_val, str_val, input, env)?;
                if matches == Val::Undef {
                    out.push(str_val);
                } else {
                    let mut count = 0usize;
                    let mut byte_pos = 0usize;
                    let mut unit_pos = 0usize;
                    let mut matches = matches;
                    let mut part = self.tmp_bytes();
                    while matches != Val::Undef && (!has_limit || (count as f64) < limit) {
                        self.tick()?;
                        let start_u = self
                            .field_val(matches, b"start")
                            .map(|v| to_f64(self.store, v) as i64)
                            .unwrap_or(0)
                            .max(0) as usize;
                        part.clear();
                        cursor_append(&raw, &mut byte_pos, &mut unit_pos, start_u, &mut part);
                        let h = self.put_bytes(&part)?;
                        out.push(Val::Str(h));
                        let end_u = self
                            .field_val(matches, b"end")
                            .map(|v| to_f64(self.store, v) as i64)
                            .unwrap_or(start_u as i64)
                            .max(start_u as i64) as usize;
                        cursor_advance(&raw, &mut byte_pos, &mut unit_pos, end_u);
                        count += 1;
                        let next_v = self.field_val(matches, b"next").unwrap_or(Val::Undef);
                        if next_v == Val::Undef {
                            matches = Val::Undef;
                        } else {
                            matches = self.evaluate_matcher(next_v, str_val, input, env)?;
                        }
                    }
                    if !has_limit || (count as f64) < limit {
                        let h = self.put_bytes(raw.get(byte_pos..).unwrap_or(&[]))?;
                        out.push(Val::Str(h));
                    }
                }
            }
        }
        self.put_arr(&out, ArrFlags::EMPTY)
    }
}

fn cursor_append(
    raw: &[u8],
    byte_pos: &mut usize,
    unit_pos: &mut usize,
    target: usize,
    out: &mut Vec<u8>,
) {
    if target < *unit_pos {
        return;
    }
    while *unit_pos < target && *byte_pos < raw.len() {
        let (r, sz) = decode_wtf8(raw, *byte_pos);
        let sz = sz.max(1);
        let add = if r >= 0x10000 { 2 } else { 1 };
        if *unit_pos + add <= target {
            if let Some(slice) = raw.get(*byte_pos..*byte_pos + sz) {
                out.extend_from_slice(slice);
            }
        } else if r >= 0x10000 {
            let u = r - 0x10000;
            let hi = 0xD800 + (u >> 10);
            encode_wtf8(hi, out);
        }
        *byte_pos += sz;
        *unit_pos += add;
    }
}

fn cursor_advance(raw: &[u8], byte_pos: &mut usize, unit_pos: &mut usize, target: usize) {
    while *unit_pos < target && *byte_pos < raw.len() {
        let (r, sz) = decode_wtf8(raw, *byte_pos);
        let sz = sz.max(1);
        let add = if r >= 0x10000 { 2 } else { 1 };
        *byte_pos += sz;
        *unit_pos += add;
    }
}
