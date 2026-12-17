//! Formatter for pre-analysed number pictures.

use jsonata_value::{Store, Val};

use crate::decimal::{Dec, dec_from_float, dec_from_val, dec_scale, dec_to_string, round_dec};
use crate::rope::Rope;
use crate::runes::{append_runes, index_rune, index_seq};
use crate::smallbuf::{CutBuf, RuneBuf, SmallDeque};
use crate::{Error, MAX_FORMAT_CHARS};

use super::{NumPic, NumProps};

fn emit_infinity(pr: &NumProps, pic: &NumPic, out: &mut Vec<u8>) -> Result<(), Error> {
    let total = pic
        .prefix
        .len()
        .checked_add(pr.infinity.len())
        .and_then(|v| v.checked_add(pic.suffix.len()))
        .unwrap_or(usize::MAX);
    if total > MAX_FORMAT_CHARS {
        return Err(Error::code("D1001"));
    }
    append_runes(out, &pic.prefix);
    append_runes(out, &pr.infinity);
    append_runes(out, &pic.suffix);
    Ok(())
}

fn emit_result(
    pr: &NumProps,
    pic: &NumPic,
    string_value: &[u32],
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let _ = pr;
    let total = pic
        .prefix
        .len()
        .checked_add(string_value.len())
        .and_then(|v| v.checked_add(pic.suffix.len()))
        .unwrap_or(usize::MAX);
    if total > MAX_FORMAT_CHARS {
        return Err(Error::code("D1001"));
    }
    append_runes(out, &pic.prefix);
    append_runes(out, string_value);
    append_runes(out, &pic.suffix);
    Ok(())
}

fn append_repeat(dst: &mut RuneBuf, r: u32, n: i64) -> Result<(), Error> {
    if n <= 0 {
        return Ok(());
    }
    if n > MAX_FORMAT_CHARS as i64 {
        return Err(Error::code("D1001"));
    }
    let new_len = dst
        .len()
        .checked_add(n as usize)
        .ok_or_else(|| Error::code("D1001"))?;
    if new_len > MAX_FORMAT_CHARS {
        return Err(Error::code("D1001"));
    }
    for _ in 0..n {
        dst.push(r);
    }
    Ok(())
}

fn check_len(dst: &[u32]) -> Result<(), Error> {
    if dst.len() > MAX_FORMAT_CHARS {
        Err(Error::code("D1001"))
    } else {
        Ok(())
    }
}

pub(super) fn format_number_impl(
    store: &Store,
    value: Val,
    pr: &NumProps,
    variables: &[NumPic; 2],
    out: &mut Vec<u8>,
) -> Result<(), Error> {
    let dv = dec_from_val(store, value);
    if !dv.ok {
        return Err(Error::code("D3030"));
    }
    if dv.nan {
        append_runes(out, &pr.nan);
        return Ok(());
    }
    let pic_idx = usize::from(dv.neg);
    let pic = variables.get(pic_idx).unwrap_or(&variables[0]);
    let has_percent = index_seq(&pic.picture, &pr.percent).is_some();
    let has_per_mille = index_seq(&pic.picture, &pr.per_mille).is_some();
    let scale_kind = if has_percent {
        100i64
    } else if has_per_mille {
        1000i64
    } else {
        1i64
    };
    let adjusted: Dec = match value {
        Val::Num(x) => {
            let adj = if scale_kind == 1 {
                x
            } else {
                x * scale_kind as f64
            };
            if adj.is_infinite() || adj.is_nan() {
                emit_infinity(pr, pic, out)?;
                return Ok(());
            }
            let a = dec_from_float(adj);
            if !a.ok {
                return Err(Error::code("D1001"));
            }
            a.dec
        }
        Val::Int(_) | Val::Big(_) => {
            if dv.inf != 0 {
                emit_infinity(pr, pic, out)?;
                return Ok(());
            }
            let power = if scale_kind == 100 {
                2
            } else if scale_kind == 1000 {
                3
            } else {
                0
            };
            dec_scale(&dv.dec, power).ok_or_else(|| Error::code("D1001"))?
        }
        _ => return Err(Error::code("D3030")),
    };

    let mut mantissa = adjusted;
    let has_exp = pic.min_exp != 0;
    let mut exponent: i64 = 0;
    if has_exp {
        if mantissa.digits.first() == Some(&b'0') {
            exponent = 0;
        } else {
            if mantissa.exponent > 3_000_000_000_000_000_000 {
                return Err(Error::code("D1001"));
            }
            exponent = (mantissa.digits.len() as i64)
                .checked_add(mantissa.exponent)
                .and_then(|v| v.checked_sub(pic.scaling_factor))
                .ok_or_else(|| Error::code("D1001"))?;
        }
        mantissa.exponent = mantissa
            .exponent
            .checked_sub(exponent)
            .ok_or_else(|| Error::code("D1001"))?;
    }
    let mut rounded = round_dec(&mantissa, pic.max_frac).ok_or_else(|| Error::code("D1001"))?;
    if has_exp
        && rounded.digits.first() != Some(&b'0')
        && (rounded.digits.len() as i64)
            .checked_add(rounded.exponent)
            .unwrap_or(i64::MAX)
            > pic.scaling_factor
    {
        let re = Dec {
            digits: rounded.digits.clone(),
            exponent: rounded.exponent - 1,
        };
        rounded = round_dec(&re, pic.max_frac).ok_or_else(|| Error::code("D1001"))?;
        if exponent >= 3_000_000_000_000_000_000 {
            return Err(Error::code("D1001"));
        }
        exponent += 1;
    }
    let mut ascii = RuneBuf::new();
    if !dec_to_string(&rounded, pic.max_frac, &mut ascii) {
        return Err(Error::code("D1001"));
    }
    let mut string_value = RuneBuf::new();
    let mut seen_dot = false;
    for &c in ascii.as_slice() {
        if c == u32::from(b'.') && !seen_dot {
            seen_dot = true;
            string_value.extend_from_slice(&pr.dec_sep);
        } else if (u32::from(b'0')..=u32::from(b'9')).contains(&c) {
            string_value.push(pr.zero_r.wrapping_add(c - u32::from(b'0')));
        } else {
            string_value.push(c);
        }
    }
    if !seen_dot {
        string_value.extend_from_slice(&pr.dec_sep);
    }
    // Trim leading and trailing zeros.
    let start = string_value
        .as_slice()
        .iter()
        .position(|&r| r != pr.zero_r)
        .unwrap_or(string_value.len());
    let mut end = string_value.len();
    while end > start && string_value.get(end - 1) == Some(&pr.zero_r) {
        end -= 1;
    }
    if start > 0 || end < string_value.len() {
        string_value = RuneBuf::from_slice(string_value.as_slice().get(start..end).unwrap_or(&[]));
    }

    // Pad integer and fractional parts.
    let mut dec_pos = index_rune(string_value.as_slice(), pr.dec_sep_r)
        .map(|p| p as i64)
        .unwrap_or(-1);
    let pad_left = pic.min_int - dec_pos;
    let pad_right = pic.min_frac - (string_value.len() as i64 - dec_pos - 1);
    if pad_left > 0 {
        let new_len = (string_value.len() as i64)
            .checked_add(pad_left)
            .unwrap_or(i64::MAX);
        if new_len > MAX_FORMAT_CHARS as i64 {
            return Err(Error::code("D1001"));
        }
        let mut padded = RuneBuf::new();
        append_repeat(&mut padded, pr.zero_r, pad_left)?;
        padded.extend_from_slice(string_value.as_slice());
        string_value = padded;
    }
    if pad_right > 0 {
        append_repeat(&mut string_value, pr.zero_r, pad_right)?;
    }
    check_len(string_value.as_slice())?;
    dec_pos = index_rune(string_value.as_slice(), pr.dec_sep_r)
        .map(|p| p as i64)
        .unwrap_or(-1);

    // Integer-part grouping.
    if pic.regular_grouping > 0 {
        let step = pic.regular_grouping;
        if dec_pos > 1 && step > 0 {
            let mut grouped = RuneBuf::new();
            for (i, &ch) in string_value.as_slice().iter().enumerate() {
                let ii = i as i64;
                if ii > 0 && ii < dec_pos && (dec_pos - ii) % step == 0 {
                    grouped.extend_from_slice(&pr.group_sep);
                }
                grouped.push(ch);
                if grouped.len() > MAX_FORMAT_CHARS {
                    return Err(Error::code("D1001"));
                }
            }
            string_value = grouped;
        }
    } else if !pic.int_groups.is_empty() {
        let positions = &pic.int_groups;
        let n = string_value.len() as i64;
        let mut used_linear = false;
        if pr.group_sep.len() == 1 {
            let mut cuts = CutBuf::new();
            let mut valid = true;
            let mut sim_dec = dec_pos;
            for &pos in positions {
                if sim_dec > pos {
                    let cut = sim_dec - pos;
                    if cut < cuts.len() as i64 || cut > n + cuts.len() as i64 {
                        valid = false;
                        break;
                    }
                    if let Some(&last) = cuts.last()
                        && cut <= last
                    {
                        valid = false;
                        break;
                    }
                    cuts.push(cut);
                    sim_dec += 1;
                }
            }
            if valid {
                let mut grouped = RuneBuf::new();
                let mut orig_idx = 0usize;
                let orig_len = string_value.len();
                for (j, &cut) in cuts.as_slice().iter().enumerate() {
                    let target = cut - j as i64;
                    if target < orig_idx as i64 || target > orig_len as i64 {
                        valid = false;
                        break;
                    }
                    let target = target as usize;
                    if target > orig_idx {
                        grouped.extend_from_slice(
                            string_value.as_slice().get(orig_idx..target).unwrap_or(&[]),
                        );
                        orig_idx = target;
                    }
                    grouped.extend_from_slice(&pr.group_sep);
                    if grouped.len() > MAX_FORMAT_CHARS {
                        return Err(Error::code("D1001"));
                    }
                }
                if valid {
                    if orig_idx < orig_len {
                        grouped.extend_from_slice(
                            string_value.as_slice().get(orig_idx..).unwrap_or(&[]),
                        );
                    }
                    string_value = grouped;
                    used_linear = true;
                }
            }
        }
        if !used_linear {
            let mut rope = Rope::new(string_value.as_slice());
            let mut cur_dec = dec_pos;
            for &pos in positions {
                if cur_dec > pos {
                    let cut = cur_dec - pos;
                    let l = rope.len() as i64;
                    if cut >= 0 {
                        rope.insert_slice(cut.min(l), &pr.group_sep);
                    } else {
                        let start = (l + cut).max(0);
                        rope.prepend_with_drop(start, &pr.group_sep);
                    }
                    cur_dec += 1;
                }
            }
            string_value = RuneBuf::from_vec(rope.flatten());
            check_len(string_value.as_slice())?;
        }
    }

    // Fractional-part grouping separators.
    dec_pos = index_rune(string_value.as_slice(), pr.dec_sep_r)
        .map(|p| p as i64)
        .unwrap_or(-1);
    if !pic.frac_groups.is_empty() {
        let m = pr.group_sep.len() as i64;
        let total_len = (string_value.len() as i64)
            .checked_add(pic.frac_groups.len() as i64 * m)
            .unwrap_or(i64::MAX);
        if total_len > MAX_FORMAT_CHARS as i64 {
            return Err(Error::code("D1001"));
        }
        let l0 = string_value.len() as i64;
        let mut pending: SmallDeque<u32, 1024> = SmallDeque::new();
        for &ch in string_value.as_slice().iter().rev() {
            pending.push_front(ch);
        }
        let mut final_vec = RuneBuf::new();
        let mut finalized = 0i64;
        for (j, &pos) in pic.frac_groups.iter().enumerate() {
            let cur_len = l0 + j as i64 * m;
            let raw = dec_pos
                .checked_add(1)
                .and_then(|v| v.checked_add(pos))
                .unwrap_or(i64::MAX);
            let q = raw.clamp(0, cur_len);
            let mut move_n = (q - finalized).max(0);
            while move_n > 0 {
                if let Some(ch) = pending.pop_front() {
                    final_vec.push(ch);
                }
                finalized += 1;
                move_n -= 1;
            }
            for &ch in pr.group_sep.iter().rev() {
                pending.push_front(ch);
            }
        }
        pending.extend_into(&mut final_vec);
        string_value = final_vec;
    }

    // Remove a trailing decimal separator.
    dec_pos = index_rune(string_value.as_slice(), pr.dec_sep_r)
        .map(|p| p as i64)
        .unwrap_or(-1);
    if dec_pos >= 0 && dec_pos == string_value.len() as i64 - 1 {
        string_value.pop();
    }

    // Exponent.
    if has_exp {
        let abs_exp = exponent.checked_abs().unwrap_or(i64::MAX) as u64;
        let mut eb_buf = [0u8; 20];
        let mut eb_len = 0usize;
        let mut tmp = abs_exp;
        loop {
            eb_buf[eb_len] = b'0' + (tmp % 10) as u8;
            eb_len += 1;
            tmp /= 10;
            if tmp == 0 {
                break;
            }
        }
        let mut string_exponent = RuneBuf::new();
        for i in (0..eb_len).rev() {
            let c = eb_buf[i];
            string_exponent.push(pr.zero_r.wrapping_add(u32::from(c - b'0')));
        }
        let pad_left_exp = pic.min_exp - string_exponent.len() as i64;
        if pad_left_exp > 0 {
            let new_len = (string_exponent.len() as i64)
                .checked_add(pad_left_exp)
                .unwrap_or(i64::MAX);
            if new_len > MAX_FORMAT_CHARS as i64 {
                return Err(Error::code("D1001"));
            }
            let mut padded = RuneBuf::new();
            append_repeat(&mut padded, pr.zero_r, pad_left_exp)?;
            padded.extend_from_slice(string_exponent.as_slice());
            string_exponent = padded;
        }
        let total = string_value
            .len()
            .checked_add(pr.exp_sep.len())
            .and_then(|v| v.checked_add(if exponent < 0 { pr.minus.len() } else { 0 }))
            .and_then(|v| v.checked_add(string_exponent.len()))
            .unwrap_or(usize::MAX);
        if total > MAX_FORMAT_CHARS {
            return Err(Error::code("D1001"));
        }
        string_value.extend_from_slice(&pr.exp_sep);
        if exponent < 0 {
            string_value.extend_from_slice(&pr.minus);
        }
        string_value.extend_from_slice(string_exponent.as_slice());
    }

    emit_result(pr, pic, string_value.as_slice(), out)
}
