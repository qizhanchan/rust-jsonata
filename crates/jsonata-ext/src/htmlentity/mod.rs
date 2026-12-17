//! HTML character reference decoding matching `he.decode` 1.2.0.
//!
//! `he.decode` runs in its default mode: named references that require a
//! semicolon only match with one, the legacy named references also match
//! without a semicolon (consuming one following `=`, letter, or digit), and
//! numeric references accept an optional semicolon. Input is handled as bytes;
//! bytes outside a reference are copied unchanged, so WTF-8 or malformed UTF-8
//! does not need to be valid Unicode.

mod entities;

use entities::{LEGACY, MAX_LEGACY_NAME_LEN, NAMED, NUMERIC_REPLACEMENTS};
use std::cmp::Ordering;

/// Appends `he.decode(text)` to `out`.
///
/// The input is not validated as UTF-8; bytes outside `&...` references are
/// copied verbatim. Decoded references always append valid UTF-8.
pub fn decode(text: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < text.len() {
        let Some(rel) = memchr::memchr(b'&', &text[i..]) else {
            out.extend_from_slice(&text[i..]);
            return;
        };
        let amp = i + rel;
        if amp > i {
            out.extend_from_slice(&text[i..amp]);
        }
        i = amp;

        if i + 1 >= text.len() {
            out.push(b'&');
            i += 1;
            continue;
        }

        if text[i + 1] == b'#' {
            if let Some((code_point, next)) = parse_numeric(text, i + 2) {
                append_codepoint(code_point, out);
                i = next;
            } else {
                out.push(b'&');
                i += 1;
            }
            continue;
        }

        let mut run_end = i + 1;
        while run_end < text.len() && text[run_end].is_ascii_alphanumeric() {
            run_end += 1;
        }
        if run_end == i + 1 {
            out.push(b'&');
            i += 1;
            continue;
        }
        let run = &text[i + 1..run_end];
        let has_semicolon = run_end < text.len() && text[run_end] == b';';

        if has_semicolon && let Some(value) = lookup(NAMED, run) {
            out.extend_from_slice(value.as_bytes());
            i = run_end + 1;
            continue;
        }

        // Legacy references match the longest listed prefix. Only one
        // optional following character (`=` in practice here) is consumed.
        let max_len = run.len().min(MAX_LEGACY_NAME_LEN);
        let mut matched = None;
        for len in (1..=max_len).rev() {
            if let Some(value) = lookup(LEGACY, &run[..len]) {
                let after = if len < run.len() {
                    Some(run[len])
                } else if run_end < text.len() {
                    Some(text[run_end])
                } else {
                    None
                };
                // he's regex has `(?!;)([=a-zA-Z0-9]?)` after the legacy name.
                if after != Some(b';') {
                    matched = Some((len, value));
                    break;
                }
            }
        }

        if let Some((len, value)) = matched {
            out.extend_from_slice(value.as_bytes());
            if len < run.len() {
                out.push(run[len]);
                i = i + 1 + len + 1;
            } else if run_end < text.len() && text[run_end] == b'=' {
                out.push(b'=');
                i = run_end + 1;
            } else {
                i = run_end;
            }
            continue;
        }

        // Unrecognized `&name`: he's final alternative returns the match
        // unchanged, which is equivalent to copying `&` and continuing.
        out.push(b'&');
        i += 1;
    }
}

fn parse_numeric(text: &[u8], start: usize) -> Option<(u32, usize)> {
    let hex = start < text.len() && (text[start] == b'x' || text[start] == b'X');
    let mut i = if hex { start + 1 } else { start };
    let digit_start = i;
    let mut code_point: u32 = 0;
    while i < text.len() {
        let c = text[i];
        let digit = if hex {
            match c {
                b'0'..=b'9' => u32::from(c - b'0'),
                b'a'..=b'f' => u32::from(c - b'a') + 10,
                b'A'..=b'F' => u32::from(c - b'A') + 10,
                _ => break,
            }
        } else if c.is_ascii_digit() {
            u32::from(c - b'0')
        } else {
            break;
        };
        // Once beyond the Unicode maximum the exact value no longer matters,
        // but all digits are still consumed and saturate before overflowing.
        if code_point <= 0x11_0000 {
            code_point = if hex {
                code_point * 16 + digit
            } else {
                code_point * 10 + digit
            };
        }
        i += 1;
    }
    if i == digit_start {
        return None;
    }
    if i < text.len() && text[i] == b';' {
        i += 1;
    }
    Some((code_point, i))
}

fn append_codepoint(code_point: u32, out: &mut Vec<u8>) {
    let mapped = match NUMERIC_REPLACEMENTS.binary_search_by_key(&code_point, |&(key, _)| key) {
        Ok(index) => NUMERIC_REPLACEMENTS[index].1,
        Err(_) => code_point,
    };
    let scalar = if mapped == 0 || mapped > 0x10_FFFF || (0xD800..=0xDFFF).contains(&mapped) {
        0xFFFD
    } else {
        mapped
    };
    append_utf8(scalar, out);
}

fn append_utf8(scalar: u32, out: &mut Vec<u8>) {
    if scalar < 0x80 {
        out.push(scalar as u8);
    } else if scalar < 0x800 {
        out.push(0xC0 | (scalar >> 6) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
    } else if scalar < 0x1_0000 {
        out.push(0xE0 | (scalar >> 12) as u8);
        out.push(0x80 | ((scalar >> 6) & 0x3F) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
    } else {
        out.push(0xF0 | (scalar >> 18) as u8);
        out.push(0x80 | ((scalar >> 12) & 0x3F) as u8);
        out.push(0x80 | ((scalar >> 6) & 0x3F) as u8);
        out.push(0x80 | (scalar & 0x3F) as u8);
    }
}

fn lookup(table: &'static [(&'static str, &'static str)], name: &[u8]) -> Option<&'static str> {
    let mut lo = 0usize;
    let mut hi = table.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let Some(&(key, value)) = table.get(mid) else {
            break;
        };
        match key.as_bytes().cmp(name) {
            Ordering::Equal => return Some(value),
            Ordering::Less => lo = mid + 1,
            Ordering::Greater => hi = mid,
        }
    }
    None
}
