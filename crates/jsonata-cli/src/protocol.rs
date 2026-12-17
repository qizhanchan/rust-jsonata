//! Shared line-protocol helpers for the `jsonata` CLI subcommands.

use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::process::ExitCode;

use jsonata_parser::ErrorValue;
use jsonata_value::{Store, Str, Val, append_number, decode, encode, encode_string, from_f64};

/// One decoded request line.
pub(crate) struct Request {
    pub store: Store,
    pub id: Val,
    expr: Option<Str>,
}

impl Request {
    /// Returns the expression bytes (empty when `expr` is missing or not a string).
    pub(crate) fn expr_bytes(&self) -> &[u8] {
        match self.expr {
            Some(s) => self.store.bytes(s),
            None => &[],
        }
    }
}

/// Decodes one JSON request line.
pub(crate) fn decode_request(line: &[u8]) -> Result<Request, jsonata_value::Error> {
    let mut store = Store::new(0);
    let root = decode(&mut store, line)?;
    let id = store.obj_get(root, b"id").unwrap_or(Val::Null);
    let expr = match store.obj_get(root, b"expr") {
        Some(Val::Str(s)) => Some(s),
        _ => None,
    };
    Ok(Request { store, id, expr })
}

/// Appends the JSON field `"id":<value>` plus a leading comma when appropriate.
pub(crate) fn append_id_field(out: &mut Vec<u8>, store: &Store, id: Val) {
    out.extend_from_slice(b"\"id\":");
    if id == Val::Undef {
        out.extend_from_slice(b"null");
    } else {
        encode(store, id, out);
    }
}

/// Appends an unsigned integer as decimal digits.
pub(crate) fn append_u32(out: &mut Vec<u8>, value: u32) {
    let store = Store::new(0);
    append_number(&store, Val::Int(i64::from(value)), out);
}

/// Appends a parser error value as JSON.
pub(crate) fn append_error_value(out: &mut Vec<u8>, value: &ErrorValue) {
    match value {
        ErrorValue::String(bytes) => encode_string(out, bytes),
        ErrorValue::Number(n) => {
            let store = Store::new(0);
            let v = from_f64(*n);
            append_number(&store, v, out);
        }
        ErrorValue::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        ErrorValue::Null => out.extend_from_slice(b"null"),
        ErrorValue::Regex => out.extend_from_slice(b"{}"),
    }
}

/// Appends a `"position"` field when present.
pub(crate) fn append_position(out: &mut Vec<u8>, position: Option<u32>) {
    if let Some(pos) = position {
        out.extend_from_slice(b",\"position\":");
        append_u32(out, pos);
    }
}

/// Appends parser error fields (`code`, `position`, `token`) after the id.
pub(crate) fn append_parse_error(out: &mut Vec<u8>, err: &jsonata_parser::Error) {
    out.extend_from_slice(b",\"code\":");
    encode_string(out, err.code.as_str().as_bytes());
    append_position(out, err.position);
    if let Some(token) = &err.token {
        out.extend_from_slice(b",\"token\":");
        append_error_value(out, token);
    }
}

/// Reads lines from stdin, calls `handle` per line, and writes one flushed
/// response line per request.
pub(crate) fn run_protocol<F>(mut handle: F) -> ExitCode
where
    F: FnMut(&[u8]) -> Vec<u8>,
{
    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = io::stdout();
    let mut writer = BufWriter::new(stdout.lock());
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {
                if line.last() == Some(&b'\n') {
                    line.pop();
                }
                let mut response = handle(&line);
                response.push(b'\n');
                if writer.write_all(&response).is_err() {
                    return ExitCode::from(1);
                }
                if writer.flush().is_err() {
                    return ExitCode::from(1);
                }
            }
            Err(_) => break,
        }
    }
    ExitCode::SUCCESS
}
