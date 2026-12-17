//! String built-ins.

use jsonata_value::{Str, Val, to_f64};

use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;
use crate::util::{bytes_index, code_point_len, code_point_offset, decode_wtf8, encode_wtf8};

use super::arg_at;

impl Interp<'_> {
    fn check_room(&self, current: usize, extra: usize) -> Result<(), Fault> {
        let used = self.store.used_bytes();
        let limit = self.store.limit();
        if used.saturating_add(current).saturating_add(extra) > limit {
            return Err(self.wrap_store_error(jsonata_value::Error::limit(limit)));
        }
        Ok(())
    }

    pub(crate) fn fn_string(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let pretty = matches!(arg_at(args, 1), Val::Bool(true));
        let s = self.stringify_val(v, pretty)?;
        Ok(Val::Str(s))
    }

    fn slice_index_f(index: f64, length: usize) -> Option<usize> {
        if index.is_nan() {
            return None;
        }
        let mut idx = if index < 0.0 {
            index.ceil()
        } else {
            index.floor()
        };
        let l = length as f64;
        if idx < 0.0 {
            idx += l;
            if idx < 0.0 {
                idx = 0.0;
            }
        }
        if idx > l {
            idx = l;
        }
        if idx < 0.0 {
            idx = 0.0;
        }
        if idx.is_nan() {
            return None;
        }
        Some(idx as usize)
    }

    pub(crate) fn fn_substring(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(sh) = v else {
            return Ok(Val::Undef);
        };
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(sh));
        let str_len = code_point_len(&raw);
        let mut start_f = to_f64(self.store, arg_at(args, 1));
        if str_len as f64 + start_f < 0.0 {
            start_f = 0.0;
        }

        let len_arg = arg_at(args, 2);
        let end_f = if len_arg != Val::Undef {
            let l_f = to_f64(self.store, len_arg);
            if l_f <= 0.0 {
                return self.put_bytes(b"").map(Val::Str);
            }
            if start_f >= 0.0 {
                start_f + l_f
            } else {
                str_len as f64 + start_f + l_f
            }
        } else {
            str_len as f64
        };
        let (Some(from), Some(to)) = (
            Self::slice_index_f(start_f, str_len),
            Self::slice_index_f(end_f, str_len),
        ) else {
            return self.put_bytes(b"").map(Val::Str);
        };
        if from >= to {
            return self.put_bytes(b"").map(Val::Str);
        }
        if from == 0 && to == str_len {
            return Ok(v);
        }
        let fb = code_point_offset(&raw, from);
        let tb = code_point_offset(&raw, to);
        self.put_bytes(raw.get(fb..tb).unwrap_or(&[])).map(Val::Str)
    }

    pub(crate) fn fn_substring_before(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(sh) = v else {
            return Ok(Val::Undef);
        };
        let mut chars = self.tmp_bytes();
        chars.clear();
        match arg_at(args, 1) {
            Val::Str(s) => chars.extend_from_slice(self.store.bytes(s)),
            other => self.append_js_string_val(other, &mut chars, false)?,
        }
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(sh));
        match bytes_index(&raw, &chars, 0) {
            None => Ok(v),
            Some(pos) => {
                if pos == raw.len() {
                    Ok(v)
                } else {
                    self.put_bytes(raw.get(..pos).unwrap_or(&[])).map(Val::Str)
                }
            }
        }
    }

    pub(crate) fn fn_substring_after(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(sh) = v else {
            return Ok(Val::Undef);
        };
        let mut chars = self.tmp_bytes();
        chars.clear();
        match arg_at(args, 1) {
            Val::Str(s) => chars.extend_from_slice(self.store.bytes(s)),
            other => self.append_js_string_val(other, &mut chars, false)?,
        }
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(sh));
        match bytes_index(&raw, &chars, 0) {
            None => Ok(v),
            Some(pos) => {
                let start = pos + chars.len();
                if start == 0 {
                    Ok(v)
                } else {
                    self.put_bytes(raw.get(start..).unwrap_or(&[]))
                        .map(Val::Str)
                }
            }
        }
    }

    fn case_ignorable(c: char) -> bool {
        !c.is_uppercase()
            && !c.is_lowercase()
            && (c == '\'' || c == '\u{2019}' || c == '\u{00B7}' || c == '\u{0387}' || {
                // Approximation for combining marks: non-alphanumeric symbols
                // treated as ignorable only when they are marks; use a small
                // range check for common combining diacritics.
                let u = c as u32;
                (0x0300..=0x036F).contains(&u)
            })
    }

    fn map_case(&mut self, raw: &[u8], upper: bool) -> Result<Str, Fault> {
        let mut out = self.tmp_bytes();
        out.clear();
        let mut i = 0usize;
        let mut count = 0usize;
        let mut prev_cased = false;
        while i < raw.len() {
            if count & 0x3FF == 0 {
                self.tick()?;
            }
            let (r, sz) = decode_wtf8(raw, i);
            let sz = sz.max(1);
            let ch = char::from_u32(r);
            if let Some(c) = ch {
                if upper {
                    for mapped in c.to_uppercase() {
                        crate::util::push_char(mapped, &mut out);
                    }
                } else if c == '\u{03A3}' {
                    let mut next_cased = false;
                    let mut j = i + sz;
                    while j < raw.len() {
                        let (nr, nsz) = decode_wtf8(raw, j);
                        let nsz = nsz.max(1);
                        if let Some(nc) = char::from_u32(nr) {
                            if Self::case_ignorable(nc) {
                                j += nsz;
                                continue;
                            }
                            next_cased = nc.is_uppercase() || nc.is_lowercase();
                        }
                        break;
                    }
                    let mapped = if prev_cased && !next_cased {
                        '\u{03C2}'
                    } else {
                        '\u{03C3}'
                    };
                    crate::util::push_char(mapped, &mut out);
                } else {
                    for mapped in c.to_lowercase() {
                        crate::util::push_char(mapped, &mut out);
                    }
                }
                if c == '\u{03A3}' && !upper {
                    if !Self::case_ignorable(c) {
                        prev_cased = false;
                    }
                } else if !Self::case_ignorable(c) {
                    prev_cased = c.is_uppercase() || c.is_lowercase();
                }
            } else {
                encode_wtf8(r, &mut out);
            }
            i += sz;
            count += 1;
        }
        self.put_bytes(&out)
    }

    pub(crate) fn fn_lowercase(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(s) = v else {
            return Ok(Val::Undef);
        };
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(s));
        let h = self.map_case(&raw, false)?;
        Ok(Val::Str(h))
    }

    pub(crate) fn fn_uppercase(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(s) = v else {
            return Ok(Val::Undef);
        };
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(s));
        let h = self.map_case(&raw, true)?;
        Ok(Val::Str(h))
    }

    pub(crate) fn fn_length(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(s) = v else {
            return Ok(Val::Int(0));
        };
        Ok(Val::Int(code_point_len(self.store.bytes(s)) as i64))
    }

    pub(crate) fn fn_trim(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(s) = v else {
            return Ok(Val::Undef);
        };
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(s));
        let mut out = self.tmp_bytes();
        out.clear();
        let mut in_space = false;
        for (i, &c) in raw.iter().enumerate() {
            if i & 0xFFF == 0 {
                self.tick()?;
                self.check_room(out.len(), 64)?;
            }
            let is_sp = matches!(c, b' ' | b'\t' | b'\n' | b'\r');
            if is_sp {
                if !in_space {
                    out.push(b' ');
                    in_space = true;
                }
            } else {
                out.push(c);
                in_space = false;
            }
        }
        let mut start = 0usize;
        let mut end = out.len();
        if start < end && out[start] == b' ' {
            start += 1;
        }
        if end > start && out[end - 1] == b' ' {
            end -= 1;
        }
        self.put_bytes(out.get(start..end).unwrap_or(&[]))
            .map(Val::Str)
    }

    pub(crate) fn fn_pad(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(sh) = v else {
            return Ok(Val::Undef);
        };
        let width = to_f64(self.store, arg_at(args, 1)).trunc();
        let mut pad_char = self.tmp_bytes();
        pad_char.clear();
        pad_char.extend_from_slice(b" ");
        let char_arg = arg_at(args, 2);
        if char_arg != Val::Undef
            && let Val::Str(cs) = char_arg
        {
            {
                let cb = self.store.bytes(cs);
                if !cb.is_empty() {
                    pad_char.clear();
                    pad_char.extend_from_slice(cb);
                }
            }
        }
        let mut raw = self.tmp_bytes();
        raw.clear();
        raw.extend_from_slice(self.store.bytes(sh));
        let str_len = code_point_len(&raw);
        let abs_width = if width < 0.0 { -width } else { width };
        let pad_length = abs_width - str_len as f64;
        if pad_length <= 0.0 {
            return Ok(v);
        }
        if pad_length > 1e7 {
            let mut e = Fault::new(ErrorCode::D2016);
            e.value = self.to_error_value(jsonata_value::from_f64(pad_length));
            return Err(e);
        }
        let char_len = code_point_len(&pad_char);
        if char_len == 0 {
            return Ok(v);
        }
        let repeat_count = (pad_length / char_len as f64).floor() as usize;
        let rem_points = (pad_length as usize) % char_len;
        let total_bytes = raw
            .len()
            .saturating_add(repeat_count.saturating_mul(pad_char.len()))
            .saturating_add(pad_char.len());
        self.check_room(0, total_bytes)?;
        let mut pad_buf = self.tmp_bytes();
        pad_buf.clear();
        for i in 0..repeat_count {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            pad_buf.extend_from_slice(&pad_char);
        }
        if rem_points > 0 {
            let end = code_point_offset(&pad_char, rem_points);
            pad_buf.extend_from_slice(pad_char.get(..end).unwrap_or(&[]));
        }
        let mut out = self.tmp_bytes();
        out.clear();
        if width > 0.0 {
            out.extend_from_slice(&raw);
            out.extend_from_slice(&pad_buf);
        } else {
            out.extend_from_slice(&pad_buf);
            out.extend_from_slice(&raw);
        }
        self.put_bytes(&out).map(Val::Str)
    }

    pub(crate) fn fn_join(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let mut sep = self.tmp_bytes();
        sep.clear();
        if let Val::Str(s) = arg_at(args, 1) {
            sep.extend_from_slice(self.store.bytes(s));
        }
        let mut out = self.tmp_bytes();
        out.clear();
        if let Val::Arr(id) = v {
            let cnt = self.store.arr_len_at(id);
            for i in 0..cnt {
                if i & 0xFFF == 0 {
                    self.tick()?;
                }
                if i > 0 {
                    self.check_room(out.len(), sep.len())?;
                    out.extend_from_slice(&sep);
                }
                let ev = self.store.arr_at_id(id, i);
                if let Val::Str(es) = ev {
                    let bytes = self.store.bytes(es);
                    self.check_room(out.len(), bytes.len())?;
                    out.extend_from_slice(bytes);
                }
            }
        } else if let Val::Str(s) = v {
            let bytes = self.store.bytes(s);
            self.check_room(out.len(), bytes.len())?;
            out.extend_from_slice(bytes);
        }
        self.put_bytes(&out).map(Val::Str)
    }

    pub(crate) fn fn_base64_encode(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(sh) = v else {
            return Ok(Val::Undef);
        };
        let raw = self.store.bytes(sh).to_vec();
        let mut binary = self.tmp_bytes();
        binary.clear();
        let mut i = 0usize;
        let mut iter = 0usize;
        while i < raw.len() {
            if iter & 0xFFF == 0 {
                self.tick()?;
                self.check_room(binary.len(), 64)?;
            }
            iter += 1;
            let (r, sz) = decode_wtf8(&raw, i);
            let sz = sz.max(1);
            if r >= 0x10000 {
                let u = r - 0x10000;
                let hi = 0xD800 + (u >> 10);
                let lo = 0xDC00 + (u & 0x3FF);
                binary.push((hi & 0xFF) as u8);
                binary.push((lo & 0xFF) as u8);
            } else {
                binary.push((r & 0xFF) as u8);
            }
            i += sz;
        }
        const ALPHABET: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = self.tmp_bytes();
        out.clear();
        let mut j = 0usize;
        while j < binary.len() {
            if (j / 3) & 0xFFF == 0 {
                self.tick()?;
            }
            let b0 = binary[j];
            let have1 = j + 1 < binary.len();
            let have2 = j + 2 < binary.len();
            let b1 = if have1 { binary[j + 1] } else { 0 };
            let b2 = if have2 { binary[j + 2] } else { 0 };
            out.push(ALPHABET[(b0 >> 2) as usize]);
            out.push(ALPHABET[(((b0 & 3) << 4) | (b1 >> 4)) as usize]);
            if have1 {
                out.push(ALPHABET[(((b1 & 15) << 2) | (b2 >> 6)) as usize]);
            } else {
                out.push(b'=');
            }
            if have2 {
                out.push(ALPHABET[(b2 & 63) as usize]);
            } else {
                out.push(b'=');
            }
            j += 3;
        }
        self.put_bytes(&out).map(Val::Str)
    }

    pub(crate) fn fn_base64_decode(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(sh) = v else {
            return Ok(Val::Undef);
        };
        let raw = self.store.bytes(sh).to_vec();
        let mut bytes = self.tmp_bytes();
        bytes.clear();
        let mut acc: u32 = 0;
        let mut bits = 0u32;
        for (i, &c) in raw.iter().enumerate() {
            if i & 0xFFF == 0 {
                self.tick()?;
            }
            if c == b'=' {
                continue;
            }
            let d = match c {
                b'A'..=b'Z' => u32::from(c - b'A'),
                b'a'..=b'z' => u32::from(c - b'a') + 26,
                b'0'..=b'9' => u32::from(c - b'0') + 52,
                b'+' => 62,
                b'/' => 63,
                _ => continue,
            };
            acc = (acc << 6) | d;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                bytes.push(((acc >> bits) & 0xFF) as u8);
            }
        }
        let mut out = self.tmp_bytes();
        out.clear();
        for (i, &b) in bytes.iter().enumerate() {
            if i & 0xFFF == 0 {
                self.tick()?;
                self.check_room(out.len(), 64)?;
            }
            if b < 0x80 {
                out.push(b);
            } else {
                out.push(0xC0 | (b >> 6));
                out.push(0x80 | (b & 0x3F));
            }
        }
        self.put_bytes(&out).map(Val::Str)
    }

    fn uri_unescaped(c: u8, component: bool) -> bool {
        if c.is_ascii_alphanumeric() {
            return true;
        }
        match c {
            b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => true,
            b';' | b',' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b'#' => {
                !component
            }
            _ => false,
        }
    }

    fn uri_encode(&mut self, v: Val, component: bool, fname: &str) -> Result<Val, Fault> {
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(sh) = v else {
            return Ok(Val::Undef);
        };
        let raw = self.store.bytes(sh).to_vec();
        let mut out = self.tmp_bytes();
        out.clear();
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut i = 0usize;
        let mut iter = 0usize;
        while i < raw.len() {
            if iter & 0xFFF == 0 {
                self.tick()?;
                self.check_room(out.len(), 64)?;
            }
            iter += 1;
            let (r, sz) = decode_wtf8(&raw, i);
            let sz = sz.max(1);
            if (0xD800..=0xDFFF).contains(&r) {
                let mut e = Fault::new(ErrorCode::D3140);
                e.value = self.to_error_value(v);
                e.set_function_name(fname.as_bytes().to_vec());
                return Err(e);
            }
            if sz == 1
                && raw
                    .get(i)
                    .is_some_and(|&c| Self::uri_unescaped(c, component))
            {
                out.push(raw[i]);
                i += 1;
                continue;
            }
            for k in 0..sz {
                let c = raw.get(i + k).copied().unwrap_or(0);
                out.push(b'%');
                out.push(HEX[((c >> 4) & 0xF) as usize]);
                out.push(HEX[(c & 0xF) as usize]);
            }
            i += sz;
        }
        self.put_bytes(&out).map(Val::Str)
    }

    fn uri_decode(&mut self, v: Val, reserved: bool, fname: &str) -> Result<Val, Fault> {
        if v == Val::Undef {
            return Ok(Val::Undef);
        }
        let Val::Str(sh) = v else {
            return Ok(Val::Undef);
        };
        let raw = self.store.bytes(sh).to_vec();
        let mut out = self.tmp_bytes();
        out.clear();
        let mut i = 0usize;
        let mut iter = 0usize;
        let bad = |this: &Self| {
            let mut e = Fault::new(ErrorCode::D3140);
            e.value = this.to_error_value(v);
            e.set_function_name(fname.as_bytes().to_vec());
            e
        };
        let hex_digit = |c: u8| -> Option<u8> {
            match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                b'A'..=b'F' => Some(c - b'A' + 10),
                _ => None,
            }
        };
        while i < raw.len() {
            if iter & 0xFFF == 0 {
                self.tick()?;
                self.check_room(out.len(), 64)?;
            }
            iter += 1;
            if raw[i] != b'%' {
                out.push(raw[i]);
                i += 1;
                continue;
            }
            if i + 2 >= raw.len() {
                return Err(bad(self));
            }
            let Some(h1) = hex_digit(raw[i + 1]) else {
                return Err(bad(self));
            };
            let Some(h2) = hex_digit(raw[i + 2]) else {
                return Err(bad(self));
            };
            let b0 = (h1 << 4) | h2;
            let need = if b0 < 0x80 {
                1usize
            } else if (0xC2..=0xDF).contains(&b0) {
                2
            } else if (0xE0..=0xEF).contains(&b0) {
                3
            } else if (0xF0..=0xF4).contains(&b0) {
                4
            } else {
                return Err(bad(self));
            };
            let mut seq = [0u8; 4];
            seq[0] = b0;
            let mut pos = i + 3;
            for slot in seq.iter_mut().take(need).skip(1) {
                if pos + 2 >= raw.len() || raw[pos] != b'%' {
                    return Err(bad(self));
                }
                let Some(x1) = hex_digit(raw[pos + 1]) else {
                    return Err(bad(self));
                };
                let Some(x2) = hex_digit(raw[pos + 2]) else {
                    return Err(bad(self));
                };
                *slot = (x1 << 4) | x2;
                pos += 3;
            }
            let (r, sz) = decode_wtf8(&seq[..need], 0);
            if sz != need || (0xD800..=0xDFFF).contains(&r) {
                return Err(bad(self));
            }
            if reserved && need == 1 {
                match b0 {
                    b';' | b',' | b'/' | b'?' | b':' | b'@' | b'&' | b'=' | b'+' | b'$' | b'#' => {
                        out.extend_from_slice(raw.get(i..pos).unwrap_or(&[]));
                        i = pos;
                        continue;
                    }
                    _ => {}
                }
            }
            out.extend_from_slice(&seq[..need]);
            i = pos;
        }
        self.put_bytes(&out).map(Val::Str)
    }

    pub(crate) fn fn_encode_url_component(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        self.uri_encode(v, true, "encodeUrlComponent")
    }

    pub(crate) fn fn_encode_url(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        self.uri_encode(v, false, "encodeUrl")
    }

    pub(crate) fn fn_decode_url_component(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        self.uri_decode(v, false, "decodeUrlComponent")
    }

    pub(crate) fn fn_decode_url(&mut self, args: &[Val]) -> Result<Val, Fault> {
        let v = arg_at(args, 0);
        self.uri_decode(v, true, "decodeUrl")
    }
}
