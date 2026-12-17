//! Fuzz driver for the JSONata regex crate.
//!
//! Protocol (one JSON request per stdin line, one result line per request):
//! `{"op":"re","a":<pattern>,"b":<flags>,"t":<text>}` ->
//!   `null` | `["<match>",<group|null>...]<start byte offset>` | `ERR` | `EXPENSIVE`
//! `{"op":"rg","a":<pattern>,"b":<flags>,"t":<text>}` ->
//!   match count | `ERR` | `EXPENSIVE`
//! Other ops print `SKIP`; unparsable input prints `BAD`.
use std::io::{self, BufRead, Write};

use jsonata_regex::{Budget, Regex, Scratch};
use serde_json::Value;

fn json_string(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return serde_json::to_string(s).unwrap_or_else(|_| String::from("null"));
    }
    // Fallback for invalid UTF-8 slices: emit a JSON string with the bytes
    // escaped as code points so the driver never panics or emits raw control
    // bytes.
    let mut out = String::from("\"");
    for &b in bytes {
        if (0x20..0x7F).contains(&b) && b != b'"' && b != b'\\' {
            out.push(b as char);
        } else {
            out.push_str(&format!("\\u{:04x}", b));
        }
    }
    out.push('"');
    out
}

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn process(line: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<Value>(line) else {
        return String::from("BAD");
    };
    let Some(obj) = v.as_object() else {
        return String::from("BAD");
    };
    let op = obj.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "re" => {
            let a = field(&v, "a");
            let b = field(&v, "b");
            let t = field(&v, "t");
            let Ok(re) = Regex::new(a.as_bytes(), b.as_bytes()) else {
                return String::from("ERR");
            };
            let mut sc = Scratch::new();
            let mut budget = Budget::default();
            match re.find_at(t.as_bytes(), 0, &mut sc, &mut budget) {
                Ok(false) => String::from("null"),
                Err(e) if e.code() == "U1004" => String::from("EXPENSIVE"),
                Err(_) => String::from("ERR"),
                Ok(true) => {
                    let Some((start, end)) = sc.match_span() else {
                        return String::from("null");
                    };
                    let mut out = String::from("[");
                    out.push_str(&json_string(t.as_bytes().get(start..end).unwrap_or(&[])));
                    for i in 1..=re.group_count() {
                        out.push(',');
                        match sc.group(i) {
                            Some((gs, ge)) => {
                                out.push_str(&json_string(t.as_bytes().get(gs..ge).unwrap_or(&[])))
                            }
                            None => out.push_str("null"),
                        }
                    }
                    out.push(']');
                    out.push_str(&start.to_string());
                    out
                }
            }
        }
        "rg" => {
            let a = field(&v, "a");
            let b = field(&v, "b");
            let t = field(&v, "t");
            let Ok(re) = Regex::new(a.as_bytes(), b.as_bytes()) else {
                return String::from("ERR");
            };
            let mut sc = Scratch::new();
            let mut budget = Budget::default();
            let text = t.as_bytes();
            let mut from = 0usize;
            let mut count = 0u64;
            loop {
                match re.find_at(text, from, &mut sc, &mut budget) {
                    Err(e) if e.code() == "U1004" => return String::from("EXPENSIVE"),
                    Err(_) => return String::from("ERR"),
                    Ok(false) => break,
                    Ok(true) => {
                        count += 1;
                        let Some(next) = sc.next_search_start(text) else {
                            break;
                        };
                        from = next;
                    }
                }
            }
            count.to_string()
        }
        _ => String::from("SKIP"),
    }
}

fn main() -> io::Result<()> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let response = process(&line);
        output.write_all(response.as_bytes())?;
        output.write_all(b"\n")?;
        output.flush()?;
    }
    Ok(())
}
