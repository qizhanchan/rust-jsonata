//! JSON encoding from a [`Store`].

use crate::number::append_number;
use crate::store::Store;
use crate::utf8::{JSON_PLAIN, decode_utf8_one};
use crate::value::Val;

const HEX: &[u8; 16] = b"0123456789abcdef";

fn append_hex4(out: &mut Vec<u8>, value: u32) {
    out.push(HEX[((value >> 12) & 0xF) as usize]);
    out.push(HEX[((value >> 8) & 0xF) as usize]);
    out.push(HEX[((value >> 4) & 0xF) as usize]);
    out.push(HEX[(value & 0xF) as usize]);
}

/// Appends a JSON string literal (including quotes) for the WTF-8 bytes in
/// `bytes` to `out`.
pub fn encode_string(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(b'"');
    let mut start = 0usize;
    let mut i = 0usize;
    loop {
        let mut scan = i;
        while let Some(&c) = bytes.get(scan) {
            if !JSON_PLAIN[c as usize] {
                break;
            }
            scan += 1;
        }
        i = scan;
        let Some(&c) = bytes.get(i) else {
            break;
        };
        out.extend_from_slice(&bytes[start..i]);
        start = i;
        if c < 0x80 {
            match c {
                b'"' | b'\\' => {
                    out.push(b'\\');
                    out.push(c);
                }
                b'\x08' => out.extend_from_slice(b"\\b"),
                b'\t' => out.extend_from_slice(b"\\t"),
                b'\n' => out.extend_from_slice(b"\\n"),
                b'\x0C' => out.extend_from_slice(b"\\f"),
                b'\r' => out.extend_from_slice(b"\\r"),
                _ => {
                    out.extend_from_slice(b"\\u00");
                    out.push(HEX[((c >> 4) & 0xF) as usize]);
                    out.push(HEX[(c & 0xF) as usize]);
                }
            }
            i += 1;
            start = i;
            continue;
        }
        // WTF-8 encoding of a lone surrogate.
        if c == 0xED
            && i + 2 < bytes.len()
            && (0xA0..=0xBF).contains(&bytes[i + 1])
            && bytes[i + 2] & 0xC0 == 0x80
        {
            let cp = (u32::from(c & 0x0F) << 12)
                | (u32::from(bytes[i + 1] & 0x3F) << 6)
                | u32::from(bytes[i + 2] & 0x3F);
            out.extend_from_slice(b"\\u");
            append_hex4(out, cp);
            i += 3;
            start = i;
            continue;
        }
        match decode_utf8_one(bytes, i) {
            Some((_, size)) => i += size,
            None => {
                out.extend_from_slice(&[0xEF, 0xBF, 0xBD]);
                i += 1;
                start = i;
            }
        }
    }
    out.extend_from_slice(&bytes[start..]);
    out.push(b'"');
}

fn append_indent(out: &mut Vec<u8>, depth: usize) {
    for _ in 0..depth.saturating_mul(2) {
        out.push(b' ');
    }
}

fn is_skipped(v: Val) -> bool {
    matches!(v, Val::Undef | Val::Func(_))
}

fn append_val(store: &Store, v: Val, out: &mut Vec<u8>, pretty: bool, depth: usize) {
    match v {
        Val::Undef | Val::Func(_) => out.extend_from_slice(b"null"),
        Val::Null => out.extend_from_slice(b"null"),
        Val::Bool(true) => out.extend_from_slice(b"true"),
        Val::Bool(false) => out.extend_from_slice(b"false"),
        Val::Int(_) | Val::Num(_) | Val::Big(_) => append_number(store, v, out),
        Val::Str(s) => encode_string(out, store.bytes(s)),
        Val::Arr(id) => {
            let vals = store.arr_vals(id);
            if vals.is_empty() {
                out.extend_from_slice(b"[]");
                return;
            }
            out.push(b'[');
            if pretty {
                out.push(b'\n');
            }
            for (i, &child) in vals.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                    if pretty {
                        out.push(b'\n');
                    }
                }
                if pretty {
                    append_indent(out, depth + 1);
                }
                append_val(store, child, out, pretty, depth + 1);
            }
            if pretty {
                out.push(b'\n');
                append_indent(out, depth);
            }
            out.push(b']');
        }
        Val::Obj(id) => {
            let entries = store.obj_entries_at(id);
            let count = entries.iter().filter(|e| !is_skipped(e.val)).count();
            if count == 0 {
                out.extend_from_slice(b"{}");
                return;
            }
            out.push(b'{');
            if pretty {
                out.push(b'\n');
            }
            let mut emitted = 0usize;
            for entry in entries {
                if is_skipped(entry.val) {
                    continue;
                }
                if emitted > 0 {
                    out.push(b',');
                    if pretty {
                        out.push(b'\n');
                    }
                }
                if pretty {
                    append_indent(out, depth + 1);
                }
                encode_string(out, store.bytes(entry.key));
                out.push(b':');
                if pretty {
                    out.push(b' ');
                }
                append_val(store, entry.val, out, pretty, depth + 1);
                emitted += 1;
            }
            if pretty {
                out.push(b'\n');
                append_indent(out, depth);
            }
            out.push(b'}');
        }
    }
}

/// Appends compact JSON for `v` to `out`.
///
/// `Undef` and `Func` are skipped as object members, become `null` in arrays,
/// and append nothing at top level.
pub fn encode(store: &Store, v: Val, out: &mut Vec<u8>) {
    if is_skipped(v) {
        return;
    }
    append_val(store, v, out, false, 0);
}

/// Appends JSON for `v` indented with two spaces, like
/// `JSON.stringify(v, null, 2)`.
pub fn encode_pretty(store: &Store, v: Val, out: &mut Vec<u8>) {
    if is_skipped(v) {
        return;
    }
    append_val(store, v, out, true, 0);
}
