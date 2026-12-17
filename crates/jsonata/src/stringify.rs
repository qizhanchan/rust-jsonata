//! `$string`, string casting, moment materialization and result encoding.

use jsonata_value::{ArrFlags, Str, Val, append_number, append_number15, encode_string};

use crate::err::{ErrorCode, Fault};
use crate::interp::Interp;

impl Interp<'_> {
    fn append_indent(&self, out: &mut Vec<u8>, depth: usize) {
        for _ in 0..depth.saturating_mul(2) {
            out.push(b' ');
        }
    }

    pub(crate) fn append_stringified(
        &mut self,
        v: Val,
        out: &mut Vec<u8>,
        pretty: bool,
        depth: usize,
        nested: bool,
    ) -> Result<(), Fault> {
        if let Some(m) = self.moment_of(v) {
            if !m.is_valid() {
                out.extend_from_slice(b"null");
                return Ok(());
            }
            let mut iso = self.tmp_bytes();
            iso.clear();
            if !m.write_iso_string(&mut iso) {
                out.extend_from_slice(b"null");
                return Ok(());
            }
            encode_string(out, &iso);
            return Ok(());
        }
        match v {
            Val::Undef => {
                if nested {
                    out.extend_from_slice(b"null");
                }
                Ok(())
            }
            Val::Null => {
                out.extend_from_slice(b"null");
                Ok(())
            }
            Val::Bool(b) => {
                out.extend_from_slice(if b { b"true" } else { b"false" });
                Ok(())
            }
            Val::Int(_) | Val::Big(_) => {
                append_number15(self.store, v, out);
                Ok(())
            }
            Val::Num(f) => {
                if f.is_nan() {
                    if nested {
                        out.extend_from_slice(b"null");
                        return Ok(());
                    }
                    let mut e = self.err(ErrorCode::D3001);
                    e.value = self.to_error_value(v);
                    return Err(e);
                }
                if f.is_infinite() {
                    let code = if nested {
                        ErrorCode::D1001
                    } else {
                        ErrorCode::D3001
                    };
                    let mut e = self.err(code);
                    e.value = self.to_error_value(v);
                    return Err(e);
                }
                append_number15(self.store, v, out);
                Ok(())
            }
            Val::Str(s) => {
                encode_string(out, self.store.bytes(s));
                Ok(())
            }
            Val::Func(_) => {
                out.extend_from_slice(b"\"\"");
                Ok(())
            }
            Val::Arr(id) => {
                let n = self.store.arr_len_at(id);
                out.push(b'[');
                if n == 0 {
                    out.push(b']');
                    return Ok(());
                }
                if pretty {
                    out.push(b'\n');
                }
                for i in 0..n {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    if i > 0 {
                        out.push(b',');
                        if pretty {
                            out.push(b'\n');
                        }
                    }
                    if pretty {
                        self.append_indent(out, depth + 1);
                    }
                    let item = self.store.arr_at_id(id, i);
                    self.append_stringified(item, out, pretty, depth + 1, true)?;
                }
                if pretty {
                    out.push(b'\n');
                    self.append_indent(out, depth);
                }
                out.push(b']');
                Ok(())
            }
            Val::Obj(id) => {
                let n = self.store.obj_len_at(id);
                let mut emitted = 0usize;
                for i in 0..n {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    if !matches!(self.store.obj_val(v, i), Val::Undef) {
                        emitted += 1;
                    }
                }
                if emitted == 0 {
                    out.extend_from_slice(b"{}");
                    return Ok(());
                }
                out.push(b'{');
                if pretty {
                    out.push(b'\n');
                }
                let mut count = 0usize;
                for i in 0..n {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    let entry = match self.store.obj_entry(v, i) {
                        Some(e) => *e,
                        None => continue,
                    };
                    if entry.val == Val::Undef {
                        continue;
                    }
                    if count > 0 {
                        out.push(b',');
                        if pretty {
                            out.push(b'\n');
                        }
                    }
                    if pretty {
                        self.append_indent(out, depth + 1);
                    }
                    encode_string(out, self.store.bytes(entry.key));
                    out.push(b':');
                    if pretty {
                        out.push(b' ');
                    }
                    self.append_stringified(entry.val, out, pretty, depth + 1, true)?;
                    count += 1;
                }
                if pretty {
                    out.push(b'\n');
                    self.append_indent(out, depth);
                }
                out.push(b'}');
                Ok(())
            }
        }
    }

    pub(crate) fn stringify_val(&mut self, mut v: Val, pretty: bool) -> Result<Str, Fault> {
        if let Val::Arr(id) = v
            && self
                .store
                .arr_flags_at(id)
                .contains(ArrFlags::OUTER_WRAPPER)
            && self.store.arr_len_at(id) > 0
        {
            v = self.store.arr_at_id(id, 0);
        }
        if let Some(m) = self.moment_of(v) {
            if !m.is_valid() {
                return self.put_bytes(b"null");
            }
            let mut iso = self.tmp_bytes();
            iso.clear();
            if !m.write_iso_string(&mut iso) {
                return self.put_bytes(b"null");
            }
            let mut out = self.tmp_bytes();
            out.clear();
            encode_string(&mut out, &iso);
            return self.put_bytes(&out);
        }
        match v {
            Val::Str(s) => return Ok(s),
            Val::Func(_) => return self.put_bytes(b""),
            Val::Num(f) if (f.is_nan() || f.is_infinite()) => {
                let mut e = self.err(ErrorCode::D3001);
                e.value = self.to_error_value(v);
                return Err(e);
            }
            _ => {}
        }
        let mut out = self.tmp_bytes();
        self.append_stringified(v, &mut out, pretty, 0, false)?;
        self.put_bytes(&out)
    }

    /// `castString`: undefined becomes the empty string.
    pub(crate) fn cast_string(&mut self, v: Val) -> Result<Str, Fault> {
        if v == Val::Undef {
            return self.put_bytes(b"");
        }
        self.stringify_val(v, false)
    }

    fn check_out_room(&self, extra: usize) -> Result<(), Fault> {
        let used = self.store.used_bytes();
        let limit = self.store.limit();
        let total = used.saturating_add(self.out.len()).saturating_add(extra);
        if total > limit {
            return Err(self.err(ErrorCode::U1002));
        }
        Ok(())
    }

    fn out_extend_checked(
        out: &mut Vec<u8>,
        store: &jsonata_value::Store,
        data: &[u8],
    ) -> Result<(), Fault> {
        let used = store.used_bytes();
        let limit = store.limit();
        if used.saturating_add(out.len()).saturating_add(data.len()) > limit {
            return Err(Fault::new(ErrorCode::U1002));
        }
        out.extend_from_slice(data);
        Ok(())
    }

    fn out_push_checked(
        out: &mut Vec<u8>,
        store: &jsonata_value::Store,
        b: u8,
    ) -> Result<(), Fault> {
        let used = store.used_bytes();
        let limit = store.limit();
        if used.saturating_add(out.len()).saturating_add(1) > limit {
            return Err(Fault::new(ErrorCode::U1002));
        }
        out.push(b);
        Ok(())
    }

    fn out_json_string_checked(
        out: &mut Vec<u8>,
        store: &jsonata_value::Store,
        bytes: &[u8],
    ) -> Result<(), Fault> {
        let used = store.used_bytes();
        let limit = store.limit();
        let estimate = bytes.len().saturating_mul(6).saturating_add(2);
        if used.saturating_add(out.len()).saturating_add(estimate) > limit {
            // Encode exactly into a small temporary only when near the limit.
            let mut tmp = Vec::new();
            encode_string(&mut tmp, bytes);
            if used.saturating_add(out.len()).saturating_add(tmp.len()) > limit {
                return Err(Fault::new(ErrorCode::U1002));
            }
            out.extend_from_slice(&tmp);
            return Ok(());
        }
        encode_string(out, bytes);
        Ok(())
    }

    fn is_omitted(&self, v: Val) -> bool {
        match v {
            Val::Undef => true,
            Val::Func(_) => self.moment_of(v).is_none(),
            _ => false,
        }
    }

    /// Encodes a value into the session output buffer with limit checking and
    /// no heap allocations in the steady state.
    pub(crate) fn encode_result(&mut self, v: Val) -> Result<(), Fault> {
        self.encode_value(v, false, 0)
    }

    fn encode_value(&mut self, v: Val, pretty: bool, depth: usize) -> Result<(), Fault> {
        stacker::maybe_grow(64 * 1024, 1024 * 1024, || {
            self.encode_value_inner(v, pretty, depth)
        })
    }

    fn encode_value_inner(&mut self, v: Val, pretty: bool, depth: usize) -> Result<(), Fault> {
        match v {
            Val::Undef => {
                Self::out_extend_checked(self.out, self.store, b"null")?;
            }
            Val::Func(_) => {
                if let Some(m) = self.moment_of(v) {
                    if !m.is_valid() {
                        Self::out_extend_checked(self.out, self.store, b"null")?;
                    } else {
                        let mut iso = self.tmp_bytes();
                        iso.clear();
                        if m.write_iso_string(&mut iso) {
                            Self::out_json_string_checked(self.out, self.store, &iso)?;
                        } else {
                            Self::out_extend_checked(self.out, self.store, b"null")?;
                        }
                    }
                } else {
                    Self::out_extend_checked(self.out, self.store, b"null")?;
                }
            }
            Val::Null => Self::out_extend_checked(self.out, self.store, b"null")?,
            Val::Bool(true) => Self::out_extend_checked(self.out, self.store, b"true")?,
            Val::Bool(false) => Self::out_extend_checked(self.out, self.store, b"false")?,
            Val::Int(_) | Val::Num(_) | Val::Big(_) => {
                append_number(self.store, v, self.out);
                self.check_out_room(0)?;
            }
            Val::Str(s) => {
                Self::out_json_string_checked(self.out, self.store, self.store.bytes(s))?;
            }
            Val::Arr(id) => {
                let n = self.store.arr_len_at(id);
                if n == 0 {
                    Self::out_extend_checked(self.out, self.store, b"[]")?;
                    return Ok(());
                }
                Self::out_push_checked(self.out, self.store, b'[')?;
                if pretty {
                    Self::out_push_checked(self.out, self.store, b'\n')?;
                }
                for i in 0..n {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    if i > 0 {
                        Self::out_push_checked(self.out, self.store, b',')?;
                        if pretty {
                            Self::out_push_checked(self.out, self.store, b'\n')?;
                        }
                    }
                    if pretty {
                        self.out_indent(depth + 1)?;
                    }
                    let item = self.store.arr_at_id(id, i);
                    self.encode_value(item, pretty, depth + 1)?;
                }
                if pretty {
                    Self::out_push_checked(self.out, self.store, b'\n')?;
                    self.out_indent(depth)?;
                }
                Self::out_push_checked(self.out, self.store, b']')?;
            }
            Val::Obj(id) => {
                let n = self.store.obj_len_at(id);
                let mut emitted = 0usize;
                for i in 0..n {
                    if i & 0xFFF == 0 {
                        self.tick()?;
                    }
                    let (key, val) = match self.store.obj_entry(v, i) {
                        Some(entry) => (entry.key, entry.val),
                        None => continue,
                    };
                    if self.is_omitted(val) {
                        continue;
                    }
                    if emitted == 0 {
                        Self::out_push_checked(self.out, self.store, b'{')?;
                        if pretty {
                            Self::out_push_checked(self.out, self.store, b'\n')?;
                        }
                    } else {
                        Self::out_push_checked(self.out, self.store, b',')?;
                        if pretty {
                            Self::out_push_checked(self.out, self.store, b'\n')?;
                        }
                    }
                    if pretty {
                        self.out_indent(depth + 1)?;
                    }
                    Self::out_json_string_checked(self.out, self.store, self.store.bytes(key))?;
                    Self::out_push_checked(self.out, self.store, b':')?;
                    if pretty {
                        Self::out_push_checked(self.out, self.store, b' ')?;
                    }
                    self.encode_value(val, pretty, depth + 1)?;
                    emitted += 1;
                }
                if emitted == 0 {
                    Self::out_extend_checked(self.out, self.store, b"{}")?;
                } else {
                    if pretty {
                        Self::out_push_checked(self.out, self.store, b'\n')?;
                        self.out_indent(depth)?;
                    }
                    Self::out_push_checked(self.out, self.store, b'}')?;
                }
            }
        }
        Ok(())
    }

    fn out_indent(&mut self, depth: usize) -> Result<(), Fault> {
        for _ in 0..depth.saturating_mul(2) {
            Self::out_push_checked(self.out, self.store, b' ')?;
        }
        Ok(())
    }
}
