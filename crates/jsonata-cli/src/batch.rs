//! `jsonata batch`: one request per line, one result or error per line.

use std::process::ExitCode;

use jsonata::{Binding, Error, Options, Session, compile};
use jsonata_value::{Store, Val, decode, encode, encode_string, to_f64};

use crate::CliConfig;
use crate::protocol;

/// Finds the raw bytes of a top-level object member value in a JSON line.
fn find_member_raw<'a>(line: &'a [u8], wanted: &[u8]) -> Option<&'a [u8]> {
    let n = line.len();
    let mut i = 0usize;
    let skip_ws = |i: &mut usize| {
        while *i < n && matches!(line.get(*i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            *i += 1;
        }
    };
    skip_ws(&mut i);
    if line.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    loop {
        skip_ws(&mut i);
        match line.get(i) {
            Some(b'}') | None => return None,
            Some(b'"') => {}
            _ => return None,
        }
        let key_start = i + 1;
        i += 1;
        while i < n {
            let c = line[i];
            if c == b'\\' {
                i += 2;
                continue;
            }
            if c == b'"' {
                break;
            }
            i += 1;
        }
        let key_end = i;
        if line.get(i) != Some(&b'"') {
            return None;
        }
        i += 1;
        skip_ws(&mut i);
        if line.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        skip_ws(&mut i);
        let value_start = i;
        let mut depth = 0i32;
        let mut in_str = false;
        while i < n {
            let c = line[i];
            if in_str {
                if c == b'\\' {
                    i += 2;
                    continue;
                }
                if c == b'"' {
                    in_str = false;
                }
                i += 1;
                continue;
            }
            match c {
                b'"' => in_str = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                }
                b',' if depth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        let value_end = i;
        let key_bytes = line.get(key_start..key_end).unwrap_or(&[]);
        if key_bytes == wanted {
            return line.get(value_start..value_end);
        }
        skip_ws(&mut i);
        if line.get(i) == Some(&b',') {
            i += 1;
            continue;
        }
        return None;
    }
}

fn field_int(store: &Store, obj: Val, key: &[u8]) -> Option<i64> {
    let v = store.obj_get(obj, key)?;
    match v {
        Val::Int(n) => Some(n),
        Val::Num(f) => Some(f as i64),
        Val::Big(_) => {
            let f = to_f64(store, v);
            Some(f as i64)
        }
        _ => None,
    }
}

fn append_error(out: &mut Vec<u8>, err: &Error) {
    out.extend_from_slice(b",\"error\":{\"code\":");
    encode_string(out, err.code.as_str().as_bytes());
    err.write_line_fields(out);
    out.push(b'}');
}

pub(crate) fn run(config: &CliConfig) -> ExitCode {
    let mut session = Session::new();
    if std::env::var_os("JSONATA_POISON").is_some() {
        session.set_poison(true);
    }
    if std::env::var("JSONATA_FROZEN_INPUT").is_ok_and(|v| v == "1") {
        session.set_frozen_input(true);
    }
    protocol::run_protocol(|line| {
        let mut out = Vec::new();
        let mut req_store = Store::new(0);
        let root = match decode(&mut req_store, line) {
            Ok(v) => v,
            Err(err) => {
                out.extend_from_slice(b"{\"id\":null,\"error\":{\"code\":");
                encode_string(&mut out, err.code_str().as_bytes());
                out.extend_from_slice(b"}}");
                return out;
            }
        };
        let id = req_store.obj_get(root, b"id").unwrap_or(Val::Null);
        out.push(b'{');
        protocol::append_id_field(&mut out, &req_store, id);

        let expr_bytes = match req_store.obj_get(root, b"expr") {
            Some(Val::Str(s)) => req_store.bytes(s).to_vec(),
            _ => Vec::new(),
        };
        let expr = match compile(&expr_bytes) {
            Ok(e) => e,
            Err(err) => {
                append_error(&mut out, &err);
                out.push(b'}');
                return out;
            }
        };

        let mut opts = Options::default();
        if let Some(d) = field_int(&req_store, root, b"depth")
            && d > 0
        {
            opts.max_depth = d as usize;
        }
        if let Some(t) = field_int(&req_store, root, b"timelimit")
            && t > 0
        {
            opts.time_limit_ms = t as u64;
        }
        if let Some(m) = field_int(&req_store, root, b"memlimit")
            && m > 0
        {
            opts.memory_limit = m as usize;
        }
        if let Some(n) = field_int(&req_store, root, b"now") {
            opts.now_ms = Some(n);
        }
        opts.profile = config.profile;
        opts.globals = config.globals.as_ref();

        let mut owned_bindings: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        if let Some(Val::Obj(bobj)) = req_store.obj_get(root, b"bindings") {
            let n = req_store.obj_len_at(bobj);
            for i in 0..n {
                let Some(entry) = req_store.obj_entry(Val::Obj(bobj), i).copied() else {
                    continue;
                };
                let name = req_store.bytes(entry.key).to_vec();
                let mut json = Vec::new();
                encode(&req_store, entry.val, &mut json);
                owned_bindings.push((name, json));
            }
        }
        let bindings: Vec<Binding<'_>> = owned_bindings
            .iter()
            .map(|(name, json)| Binding { name, json })
            .collect();
        opts.bindings = &bindings;

        let data_raw: &[u8] = find_member_raw(line, b"data").unwrap_or(&[]);
        match expr.eval_json(&mut session, data_raw, &opts) {
            Ok(None) => out.extend_from_slice(b",\"undefined\":true"),
            Ok(Some(bytes)) => {
                out.extend_from_slice(b",\"result\":");
                out.extend_from_slice(bytes);
            }
            Err(err) => append_error(&mut out, &err),
        }
        out.push(b'}');
        out
    })
}
