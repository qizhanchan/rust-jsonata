#![forbid(unsafe_code)]
//! Line-protocol driver used by `tools/fuzz/value-fuzz.mjs`.
//!
//! For each input line: decode it as JSON and print the compact encoding, or
//! `ERR` if decoding fails. When the decoded value is a two-element array the
//! line continues with tab-separated compare, arithmetic results and the
//! 15-significant-digit form of the first element.

use std::io::{self, BufRead, BufWriter, Write};

use jsonata_value::{
    Store, add, append_number15, compare_numbers, decode, div, encode, mul, rem, sub,
};

fn push_i32(out: &mut Vec<u8>, value: i32) {
    if value < 0 {
        out.push(b'-');
    }
    let mut mag = value.unsigned_abs();
    let mut buf = [0u8; 10];
    let mut n = 0usize;
    loop {
        buf[n] = b'0' + (mag % 10) as u8;
        n += 1;
        mag /= 10;
        if mag == 0 {
            break;
        }
    }
    for i in 0..n {
        out.push(buf[n - 1 - i]);
    }
}

fn main() -> io::Result<()> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut output = BufWriter::new(stdout.lock());
    let mut line = Vec::new();
    let mut out = Vec::new();
    let mut store = Store::new(1 << 30);
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let mut bytes = line.as_slice();
        if let Some(rest) = bytes.strip_suffix(b"\n") {
            bytes = rest;
        }
        if let Some(rest) = bytes.strip_suffix(b"\r") {
            bytes = rest;
        }
        store.reset();
        out.clear();
        match decode(&mut store, bytes) {
            Err(_) => {
                output.write_all(b"ERR\n")?;
                output.flush()?;
                continue;
            }
            Ok(v) => {
                encode(&store, v, &mut out);
                if store.arr_len(v) == 2 {
                    let a = store.arr_at(v, 0);
                    let b = store.arr_at(v, 1);
                    out.push(b'\t');
                    push_i32(&mut out, compare_numbers(&store, a, b));
                    out.push(b'\t');
                    encode(&store, add(&store, a, b), &mut out);
                    out.push(b'\t');
                    encode(&store, sub(&store, a, b), &mut out);
                    out.push(b'\t');
                    encode(&store, mul(&store, a, b), &mut out);
                    out.push(b'\t');
                    encode(&store, div(&store, a, b), &mut out);
                    out.push(b'\t');
                    encode(&store, rem(&store, a, b), &mut out);
                    out.push(b'\t');
                    append_number15(&store, a, &mut out);
                }
                out.push(b'\n');
                output.write_all(&out)?;
                output.flush()?;
            }
        }
    }
    Ok(())
}
