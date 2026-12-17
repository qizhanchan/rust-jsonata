#![forbid(unsafe_code)]
//! Fuzz driver for the JSONata format crate.
//!
//! Implements the `fn`, `fi`, `fd` and `pd` operations of the regex/format
//! fuzz protocol. Other operations print `SKIP`; invalid input prints `BAD`.

use std::io::{self, BufRead, Write};

use jsonata_format::{
    NumberOptions, format_datetime, format_integer, format_number, parse_datetime,
};
use jsonata_value::{Store, Val, decode, encode_string};

fn field_bytes(store: &Store, obj: Val, key: &[u8]) -> Vec<u8> {
    match store.obj_get(obj, key) {
        Some(Val::Str(s)) => store.bytes(s).to_vec(),
        _ => Vec::new(),
    }
}

fn main() -> io::Result<()> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let mut line = Vec::new();
    let mut out = Vec::new();
    let options = NumberOptions::default();
    let mut store = Store::new(1 << 30);
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        out.clear();
        store.reset();
        let Ok(obj) = decode(&mut store, &line) else {
            output.write_all(b"BAD\n")?;
            output.flush()?;
            continue;
        };
        let op = field_bytes(&store, obj, b"op");
        let mut res = Vec::new();
        match op.as_slice() {
            b"fn" => {
                let a = field_bytes(&store, obj, b"a");
                let n = store.obj_get(obj, b"n").unwrap_or(Val::Undef);
                match format_number(&store, n, &a, &options, &mut res) {
                    Ok(()) => encode_string(&mut out, &res),
                    Err(err) => out.extend_from_slice(format!("ERR {}", err.code).as_bytes()),
                }
            }
            b"fi" => {
                let a = field_bytes(&store, obj, b"a");
                let n = store.obj_get(obj, b"n").unwrap_or(Val::Undef);
                match format_integer(&store, n, &a, &mut res) {
                    Ok(()) => encode_string(&mut out, &res),
                    Err(err) => out.extend_from_slice(format!("ERR {}", err.code).as_bytes()),
                }
            }
            b"fd" => {
                let a = field_bytes(&store, obj, b"a");
                let b_present = store.obj_get(obj, b"b").is_some();
                let b = field_bytes(&store, obj, b"b");
                let ms = match store.obj_get(obj, b"n") {
                    Some(Val::Int(x)) => x,
                    _ => 0,
                };
                let timezone = if b_present { Some(b.as_slice()) } else { None };
                match format_datetime(ms, Some(&a), timezone, &mut res) {
                    Ok(()) => encode_string(&mut out, &res),
                    Err(err) => out.extend_from_slice(format!("ERR {}", err.code).as_bytes()),
                }
            }
            b"pd" => {
                let a = field_bytes(&store, obj, b"a");
                let b_present = store.obj_get(obj, b"b").is_some();
                let b = field_bytes(&store, obj, b"b");
                let picture = if b_present { Some(b.as_slice()) } else { None };
                match parse_datetime(&a, picture, 1_800_000_000_123) {
                    Ok(Some(ms)) => out.extend_from_slice(ms.to_string().as_bytes()),
                    Ok(None) => out.extend_from_slice(b"undefined"),
                    Err(err) => out.extend_from_slice(format!("ERR {}", err.code).as_bytes()),
                }
            }
            _ => out.extend_from_slice(b"SKIP"),
        }
        out.push(b'\n');
        output.write_all(&out)?;
        output.flush()?;
    }
    Ok(())
}
