#![forbid(unsafe_code)]
//! Line-oriented fuzz driver for jsonata-ext.
//!
//! Protocol (one JSON request per stdin line, one result line per request):
//! `{"op":"p","a":<string>}` -> `<millis|invalid>|<default format>`
//! `{"op":"pf","a":<string>,"b":<format>}` -> `<millis|invalid>|<default format>`
//! `{"op":"h","a":<string>}` -> decoded HTML entities
//! `{"op":"f","n":<millis>,"f":<format>,"a"?:<string>,"b"?:<string>}`
//!   -> `<formatted>|<millis|invalid>|<default format>`
//! Newlines inside a result are replaced with spaces.

use jsonata_ext::{htmlentity, moment::Moment};
use serde_json::Value;
use std::io::{self, BufRead, Write};

const NOW_MS: i64 = 1_800_000_000_123;

fn string_field(object: &serde_json::Map<String, Value>, key: &str) -> Option<Vec<u8>> {
    match object.get(key) {
        Some(Value::String(text)) => Some(text.as_bytes().to_vec()),
        _ => None,
    }
}

fn skip_ws(line: &[u8], mut i: usize) -> usize {
    while matches!(line.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        i += 1;
    }
    i
}

fn skip_string(line: &[u8], mut i: usize) -> usize {
    if line.get(i) != Some(&b'"') {
        return i;
    }
    i += 1;
    while let Some(&byte) = line.get(i) {
        i += 1;
        if byte == b'\\' {
            i += 1;
        } else if byte == b'"' {
            break;
        }
    }
    i
}

fn skip_value(line: &[u8], mut i: usize) -> usize {
    i = skip_ws(line, i);
    match line.get(i) {
        Some(b'"') => skip_string(line, i),
        Some(b'{' | b'[') => {
            let mut depth = 0i32;
            while let Some(&byte) = line.get(i) {
                match byte {
                    b'"' => {
                        i = skip_string(line, i);
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        i += 1;
                        if depth == 0 {
                            break;
                        }
                        continue;
                    }
                    _ => {}
                }
                i += 1;
            }
            i
        }
        _ => {
            while let Some(&byte) = line.get(i) {
                if matches!(byte, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                    break;
                }
                i += 1;
            }
            i
        }
    }
}

/// Extracts a top-level numeric field from the raw request using Rust's
/// correctly rounded float parser (serde_json's fast float path can round
/// large fractional values incorrectly).
fn raw_number_field(line: &[u8], key: &str) -> Option<f64> {
    let mut i = skip_ws(line, 0);
    if line.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    loop {
        i = skip_ws(line, i);
        if line.get(i) == Some(&b'}') || line.get(i).is_none() {
            return None;
        }
        if line.get(i) != Some(&b'"') {
            return None;
        }
        let key_start = i;
        i = skip_string(line, i);
        let key_text: String = serde_json::from_slice(line.get(key_start..i)?).ok()?;
        i = skip_ws(line, i);
        if line.get(i) != Some(&b':') {
            return None;
        }
        i = skip_ws(line, i + 1);
        if key_text == key {
            let start = i;
            while let Some(&byte) = line.get(i) {
                if byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E') {
                    i += 1;
                } else {
                    break;
                }
            }
            let token = std::str::from_utf8(line.get(start..i)?).ok()?;
            return token.parse::<f64>().ok();
        }
        i = skip_value(line, i);
        i = skip_ws(line, i);
        match line.get(i) {
            Some(b',') => i += 1,
            _ => return None,
        }
    }
}

fn number_field(line: &[u8], object: &serde_json::Map<String, Value>, key: &str) -> f64 {
    if let Some(value) = raw_number_field(line, key) {
        return value;
    }
    match object.get(key) {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
        _ => f64::NAN,
    }
}

fn append_status(moment: &Moment, out: &mut Vec<u8>) {
    if moment.is_valid() {
        let mut value = moment.value_of();
        if value == 0 {
            out.push(b'0');
        } else {
            let mut digits = Vec::new();
            if value < 0 {
                out.push(b'-');
                value = -value;
            }
            while value > 0 {
                digits.push(b'0' + (value % 10) as u8);
                value /= 10;
            }
            digits.reverse();
            out.extend_from_slice(&digits);
        }
    } else {
        out.extend_from_slice(b"invalid");
    }
    out.push(b'|');
}

fn main() -> io::Result<()> {
    let stdin = io::stdin();
    let mut input = stdin.lock();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line)? > 0 {
        let mut result = Vec::new();
        if let Ok(Value::Object(request)) = serde_json::from_slice::<Value>(&line) {
            let op = string_field(&request, "op").unwrap_or_default();
            if op == b"h" {
                let a = string_field(&request, "a").unwrap_or_default();
                htmlentity::decode(&a, &mut result);
            } else {
                let a = string_field(&request, "a");
                let b = string_field(&request, "b").unwrap_or_default();
                let moment = if op == b"p" {
                    Moment::parse(&a.unwrap_or_default(), NOW_MS)
                } else if op == b"pf" {
                    Moment::parse_format(&a.unwrap_or_default(), &b, NOW_MS)
                } else {
                    let mut m = Moment::from_millis(number_field(&line, &request, "n"));
                    if let Some(text) = &a {
                        m = m.with_utc_offset_text(text, b.first() == Some(&b'!'));
                    }
                    let picture = string_field(&request, "f").unwrap_or_default();
                    m.format(Some(&picture), &mut result);
                    result.push(b'|');
                    append_status(&m, &mut result);
                    m.format_default(&mut result);
                    for byte in &mut result {
                        if *byte == b'\n' {
                            *byte = b' ';
                        }
                    }
                    result.push(b'\n');
                    output.write_all(&result)?;
                    output.flush()?;
                    line.clear();
                    continue;
                };
                append_status(&moment, &mut result);
                moment.format_default(&mut result);
            }
        }
        for byte in &mut result {
            if *byte == b'\n' {
                *byte = b' ';
            }
        }
        result.push(b'\n');
        output.write_all(&result)?;
        output.flush()?;
        line.clear();
    }
    Ok(())
}
