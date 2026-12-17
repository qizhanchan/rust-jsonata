//! Strict JSON decoding into a [`Store`].

use crate::error::{Error, ErrorCode};
use crate::number::parse_number_valid;
use crate::store::{MAX_VALUE_DEPTH, Store};
use crate::utf8::{JSON_PLAIN, decode_utf8_one, encode_wtf8};
use crate::value::{Str, Val};

/// Decodes one strict RFC 8259 JSON value into `store`.
///
/// Nesting deeper than 1000 containers fails with `U1003`. Lone surrogate
/// escapes are stored as WTF-8. On failure the store is rolled back to its
/// state before the call.
pub fn decode(store: &mut Store, data: &[u8]) -> Result<Val, Error> {
    let mark = store.mark();
    let mut parser = Parser {
        store,
        data,
        i: 0,
        #[cfg(test)]
        work: 0,
    };
    let result = parser.parse_document();
    if result.is_err() {
        parser.store.rollback(mark);
    }
    result
}

struct Parser<'a> {
    store: &'a mut Store,
    data: &'a [u8],
    i: usize,
    #[cfg(test)]
    work: usize,
}

fn rollback_string(store: &mut Store, base_off: usize, base_used: usize) {
    store.bytes.truncate(base_off);
    store.used = base_used;
}

fn hex4_at(data: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    if end > data.len() {
        return None;
    }
    let mut value = 0u32;
    for k in 0..4 {
        let c = *data.get(at + k)?;
        let h = match c {
            b'0'..=b'9' => u32::from(c - b'0'),
            b'a'..=b'f' => u32::from(c - b'a') + 10,
            b'A'..=b'F' => u32::from(c - b'A') + 10,
            _ => return None,
        };
        value = (value << 4) | h;
    }
    Some(value)
}

fn is_digit(c: u8) -> bool {
    c.is_ascii_digit()
}

impl Parser<'_> {
    fn space(&mut self) {
        let data = self.data;
        while let Some(&c) = data.get(self.i) {
            match c {
                b' ' | b'\t' | b'\n' | b'\r' => self.i += 1,
                _ => return,
            }
        }
    }

    fn literal(&mut self, word: &[u8]) -> Result<(), Error> {
        for &want in word {
            let Some(&got) = self.data.get(self.i) else {
                return Err(Error::json(self.i, "unexpected end of JSON input"));
            };
            if got != want {
                return Err(Error::json(self.i, "invalid literal"));
            }
            self.i += 1;
        }
        Ok(())
    }

    fn scan_number(&mut self) -> Result<(), Error> {
        let data = self.data;
        let n = data.len();
        let mut i = self.i;
        if i < n && data.get(i) == Some(&b'-') {
            i += 1;
        }
        if i >= n || !data.get(i).is_some_and(|&c| is_digit(c)) {
            return Err(Error::json(i, "invalid number"));
        }
        if data.get(i) == Some(&b'0') {
            i += 1;
        } else {
            while i < n && data.get(i).is_some_and(|&c| is_digit(c)) {
                i += 1;
            }
        }
        if i < n && data.get(i) == Some(&b'.') {
            i += 1;
            if i >= n || !data.get(i).is_some_and(|&c| is_digit(c)) {
                return Err(Error::json(i, "invalid number fraction"));
            }
            while i < n && data.get(i).is_some_and(|&c| is_digit(c)) {
                i += 1;
            }
        }
        if i < n && matches!(data.get(i), Some(b'e' | b'E')) {
            i += 1;
            if i < n && matches!(data.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            if i >= n || !data.get(i).is_some_and(|&c| is_digit(c)) {
                return Err(Error::json(i, "invalid number exponent"));
            }
            while i < n && data.get(i).is_some_and(|&c| is_digit(c)) {
                i += 1;
            }
        }
        self.i = i;
        Ok(())
    }

    fn parse_string(&mut self) -> Result<Str, Error> {
        let data = self.data;
        let store = &mut *self.store;
        let base_off = store.bytes.len();
        let base_used = store.used;
        self.i += 1; // opening quote
        let mut start = self.i;
        loop {
            // Copy the longest run of plain ASCII bytes, so each byte of the
            // input is examined once.
            let mut scan = self.i;
            while let Some(&c) = data.get(scan) {
                if !JSON_PLAIN[c as usize] {
                    break;
                }
                scan += 1;
            }
            #[cfg(test)]
            {
                self.work += scan - self.i + 1;
            }
            if scan > start
                && let Err(e) = store.append_bytes_charged(&data[start..scan])
            {
                rollback_string(store, base_off, base_used);
                return Err(e);
            }
            start = scan;
            self.i = scan;
            let Some(&c) = data.get(self.i) else {
                rollback_string(store, base_off, base_used);
                return Err(Error::json(self.i, "unterminated string"));
            };
            if c == b'"' {
                let len = store.bytes.len() - base_off;
                self.i += 1;
                return Ok(Str {
                    off: base_off as u32,
                    len: len as u32,
                });
            }
            if c < 0x20 {
                rollback_string(store, base_off, base_used);
                return Err(Error::json(self.i, "control character in string"));
            }
            if c == b'\\' {
                let backslash = self.i;
                self.i += 1;
                if self.i >= data.len() {
                    rollback_string(store, base_off, base_used);
                    return Err(Error::json(self.i, "unexpected end of string escape"));
                }
                let esc = data[self.i];
                self.i += 1;
                let mut buf = [0u8; 4];
                let n = match esc {
                    b'"' | b'\\' | b'/' => {
                        buf[0] = esc;
                        1
                    }
                    b'b' => {
                        buf[0] = 0x08;
                        1
                    }
                    b'f' => {
                        buf[0] = 0x0C;
                        1
                    }
                    b'n' => {
                        buf[0] = b'\n';
                        1
                    }
                    b'r' => {
                        buf[0] = b'\r';
                        1
                    }
                    b't' => {
                        buf[0] = b'\t';
                        1
                    }
                    b'u' => {
                        let Some(r) = hex4_at(data, self.i) else {
                            rollback_string(store, base_off, base_used);
                            return Err(Error::json(self.i, "invalid unicode escape"));
                        };
                        self.i += 4;
                        let mut cp = r;
                        if (0xD800..=0xDBFF).contains(&r)
                            && self.i + 6 <= data.len()
                            && data.get(self.i) == Some(&b'\\')
                            && data.get(self.i + 1) == Some(&b'u')
                            && let Some(r2) = hex4_at(data, self.i + 2)
                            && (0xDC00..=0xDFFF).contains(&r2)
                        {
                            cp = 0x10000 + ((r - 0xD800) << 10) + (r2 - 0xDC00);
                            self.i += 6;
                        }
                        encode_wtf8(cp, &mut buf)
                    }
                    _ => {
                        rollback_string(store, base_off, base_used);
                        return Err(Error::json(backslash, "invalid escape character"));
                    }
                };
                if let Err(e) = store.append_bytes_charged(&buf[..n]) {
                    rollback_string(store, base_off, base_used);
                    return Err(e);
                }
                start = self.i;
                continue;
            }
            match decode_utf8_one(data, self.i) {
                Some((_, size)) => self.i += size,
                None => {
                    if let Err(e) = store.append_bytes_charged(&[0xEF, 0xBF, 0xBD]) {
                        rollback_string(store, base_off, base_used);
                        return Err(e);
                    }
                    self.i += 1;
                    start = self.i;
                }
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Val, Error> {
        if self.i >= self.data.len() {
            return Err(Error::json(self.i, "unexpected end of JSON input"));
        }
        let c = self.data[self.i];
        match c {
            b'{' => {
                if depth >= 8 && depth.is_multiple_of(8) {
                    stacker::maybe_grow(64 * 1024, 1024 * 1024, || self.parse_object(depth))
                } else {
                    self.parse_object(depth)
                }
            }
            b'[' => {
                if depth >= 8 && depth.is_multiple_of(8) {
                    stacker::maybe_grow(64 * 1024, 1024 * 1024, || self.parse_array(depth))
                } else {
                    self.parse_array(depth)
                }
            }
            b'"' => {
                let s = self.parse_string()?;
                Ok(Val::Str(s))
            }
            b't' => {
                self.literal(b"true")?;
                Ok(Val::Bool(true))
            }
            b'f' => {
                self.literal(b"false")?;
                Ok(Val::Bool(false))
            }
            b'n' => {
                self.literal(b"null")?;
                Ok(Val::Null)
            }
            _ => {
                let start = self.i;
                self.scan_number()?;
                let text = &self.data[start..self.i];
                match parse_number_valid(self.store, text) {
                    Ok(v) => Ok(v),
                    Err(e) if e.code == ErrorCode::Json => {
                        Err(Error::json(start, "invalid number"))
                    }
                    Err(e) => Err(e),
                }
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Val, Error> {
        let data = self.data;
        if depth.saturating_add(1) > MAX_VALUE_DEPTH as usize {
            return Err(Error::depth(Some(self.i)));
        }
        self.i += 1;
        let entry_base = self.store.scratch_entries.len();
        let idx_base = self.store.scratch_idx.len();
        self.space();
        if self.i < data.len() && data[self.i] == b'}' {
            self.i += 1;
            return self.store.commit_scratch_obj(entry_base, idx_base);
        }
        loop {
            self.space();
            if self.i >= data.len() {
                return Err(Error::json(self.i, "unexpected end of JSON input"));
            }
            if data[self.i] != b'"' {
                return Err(Error::json(
                    self.i,
                    "invalid character looking for object key",
                ));
            }
            let key = self.parse_string()?;
            self.space();
            if self.i >= data.len() {
                return Err(Error::json(self.i, "unexpected end of JSON input"));
            }
            if data[self.i] != b':' {
                return Err(Error::json(self.i, "invalid character after object key"));
            }
            self.i += 1;
            self.space();
            let val = self.value(depth + 1)?;
            self.store.scratch_obj_add(entry_base, idx_base, key, val)?;
            self.space();
            if self.i >= data.len() {
                return Err(Error::json(self.i, "unexpected end of JSON input"));
            }
            if data[self.i] == b'}' {
                self.i += 1;
                return self.store.commit_scratch_obj(entry_base, idx_base);
            }
            if data[self.i] != b',' {
                return Err(Error::json(self.i, "invalid character after object member"));
            }
            self.i += 1;
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Val, Error> {
        let data = self.data;
        if depth.saturating_add(1) > MAX_VALUE_DEPTH as usize {
            return Err(Error::depth(Some(self.i)));
        }
        self.i += 1;
        let base = self.store.scratch_vals.len();
        self.space();
        if self.i < data.len() && data[self.i] == b']' {
            self.i += 1;
            return self.store.commit_scratch_arr(base);
        }
        loop {
            self.space();
            let val = self.value(depth + 1)?;
            self.store.scratch_vals_push(val)?;
            self.space();
            if self.i >= data.len() {
                return Err(Error::json(self.i, "unexpected end of JSON input"));
            }
            if data[self.i] == b']' {
                self.i += 1;
                return self.store.commit_scratch_arr(base);
            }
            if data[self.i] != b',' {
                return Err(Error::json(self.i, "invalid character after array element"));
            }
            self.i += 1;
        }
    }

    fn parse_document(&mut self) -> Result<Val, Error> {
        self.space();
        let value = self.value(0)?;
        self.space();
        if self.i != self.data.len() {
            return Err(Error::json(self.i, "trailing data after JSON value"));
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_string_work(content: &[u8]) -> usize {
        let mut json = Vec::with_capacity(content.len() + 2);
        json.push(b'"');
        json.extend_from_slice(content);
        json.push(b'"');
        let mut store = Store::new(0);
        let mut parser = Parser {
            store: &mut store,
            data: &json,
            i: 0,
            work: 0,
        };
        parser.parse_string().expect("parse string");
        parser.work
    }

    #[test]
    fn long_mixed_string_is_scanned_linearly() {
        let pattern = "a中";
        let mut content = Vec::new();
        while content.len() < 800_000 {
            content.extend_from_slice(pattern.as_bytes());
        }
        let work = decode_string_work(&content);
        assert!(
            work >= content.len() / 4 && work <= content.len() * 2,
            "work {work} for {} bytes",
            content.len()
        );

        let plain = vec![b'a'; 800_000];
        let work = decode_string_work(&plain);
        assert!(
            work >= plain.len() / 2 && work <= plain.len() * 2,
            "work {work} for {} bytes",
            plain.len()
        );
    }
}
