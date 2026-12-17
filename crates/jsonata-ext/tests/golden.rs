//! Golden integration tests for moment.jsonl and unescape.jsonl.

use jsonata_ext::{htmlentity, moment::Moment};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

const NOW_MS: i64 = 1_800_000_000_123;

fn testdata(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/moment")
        .join(file)
}

fn as_format(moment: Moment) -> String {
    let mut out = Vec::new();
    moment.format_default(&mut out);
    String::from_utf8(out).unwrap_or_default()
}

fn iso(moment: Moment) -> String {
    moment.to_iso_string().unwrap_or_default()
}

fn format_with(moment: Moment, picture: &[u8]) -> String {
    let mut out = Vec::new();
    moment.format(Some(picture), &mut out);
    String::from_utf8(out).unwrap_or_default()
}

fn string_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => String::new(),
    }
}

fn number_value(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.0),
        _ => 0.0,
    }
}

#[test]
fn moment_golden() {
    let data = fs::read_to_string(testdata("moment.jsonl")).unwrap();
    let mut total = 0usize;
    let mut failures = 0usize;
    let mut by_op = std::collections::BTreeMap::new();
    for (line_index, line) in data.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line)
            .unwrap_or_else(|err| panic!("line {}: bad JSON: {err}", line_index + 1));
        let object = value.as_object().unwrap();
        let op = object.get("op").and_then(Value::as_str).unwrap_or("");
        *by_op.entry(op.to_string()).or_insert(0usize) += 1;
        total += 1;

        let in_value = object.get("in");
        let out_text = object.get("out").and_then(Value::as_str).unwrap_or("");
        let def_text = object.get("def").and_then(Value::as_str).unwrap_or("");
        let fmt_text = object.get("fmt").and_then(Value::as_str).unwrap_or("");
        let utc_text = object.get("utc").and_then(Value::as_str).unwrap_or("");
        let json_expected = object.get("json").and_then(Value::as_str).unwrap_or("");

        let mut local_fail = |msg: String| {
            failures += 1;
            if failures <= 30 {
                eprintln!("line {}: {msg}", line_index + 1);
            }
        };

        if op == "format" {
            let ms = number_value(object.get("ms")) as i64;
            let mut m = Moment::from_millis(ms);
            if let Some(off) = object.get("off")
                && !off.is_null()
            {
                let keep = object.get("keep").and_then(Value::as_bool).unwrap_or(false);
                if let Value::String(text) = off {
                    m = m.with_utc_offset_text(text.as_bytes(), keep);
                } else {
                    m = m.with_utc_offset_number(number_value(Some(off)), keep);
                }
            }
            let got = format_with(m, fmt_text.as_bytes());
            if got != out_text {
                local_fail(format!(
                    "format {fmt_text:?}: got {got:?} want {out_text:?}"
                ));
            }
            let got_def = as_format(m);
            if got_def != def_text {
                local_fail(format!(
                    "def {fmt_text:?}: got {got_def:?} want {def_text:?}"
                ));
            }
            let got_json = iso(m);
            if got_json != json_expected {
                local_fail(format!(
                    "json {fmt_text:?}: got {got_json:?} want {json_expected:?}"
                ));
            }
        } else if op == "parse" || op == "parsefmt" {
            let m = if op == "parse" {
                match in_value {
                    Some(Value::String(text)) => Moment::parse(text.as_bytes(), NOW_MS),
                    Some(Value::Number(number)) => {
                        Moment::from_millis(number.as_f64().unwrap_or(f64::NAN))
                    }
                    _ => Moment::invalid(),
                }
            } else {
                let text = if let Some(Value::String(text)) = in_value {
                    text.as_bytes().to_vec()
                } else {
                    Vec::new()
                };
                let picture = object.get("pic").and_then(Value::as_str).unwrap_or("");
                Moment::parse_format(&text, picture.as_bytes(), NOW_MS)
            };
            let want_valid = object
                .get("valid")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if m.is_valid() != want_valid {
                local_fail(format!(
                    "{op} in {} pic {:?}: valid {} want {want_valid}",
                    string_value(object.get("in")),
                    object.get("pic").and_then(Value::as_str).unwrap_or(""),
                    m.is_valid()
                ));
            } else if want_valid {
                let want_ms = number_value(object.get("ms")) as i64;
                if m.value_of() != want_ms {
                    local_fail(format!(
                        "{op} in {}: ms {} want {want_ms}",
                        string_value(object.get("in")),
                        m.value_of()
                    ));
                }
                if iso(m) != json_expected {
                    local_fail(format!(
                        "{op} in {}: json {:?} want {:?}",
                        string_value(object.get("in")),
                        iso(m),
                        json_expected
                    ));
                }
            }
            let got_fmt = as_format(m);
            if got_fmt != fmt_text {
                local_fail(format!(
                    "{op} in {}: fmt {got_fmt:?} want {fmt_text:?}",
                    string_value(object.get("in"))
                ));
            }
            let got_utc = as_format(m.utc());
            if got_utc != utc_text {
                local_fail(format!(
                    "{op} in {}: utc {got_utc:?} want {utc_text:?}",
                    string_value(object.get("in"))
                ));
            }
        } else {
            local_fail(format!("unknown op {op:?}"));
        }
    }
    eprintln!("moment golden: total {total}, by op {by_op:?}, failures {failures}");
    assert!(by_op.get("parse").copied().unwrap_or(0) >= 8000);
    assert!(by_op.get("format").copied().unwrap_or(0) >= 7000);
    assert!(by_op.get("parsefmt").copied().unwrap_or(0) >= 4000);
    assert_eq!(failures, 0, "{failures} golden failures");
}

#[test]
fn unescape_golden() {
    let data = fs::read_to_string(testdata("unescape.jsonl")).unwrap();
    let mut total = 0usize;
    let mut failures = 0usize;
    for (line_index, line) in data.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line)
            .unwrap_or_else(|err| panic!("line {}: bad JSON: {err}", line_index + 1));
        let input = value
            .get("in")
            .and_then(Value::as_str)
            .unwrap_or("")
            .as_bytes();
        let expected = value.get("out").and_then(Value::as_str).unwrap_or("");
        let mut out = Vec::new();
        htmlentity::decode(input, &mut out);
        total += 1;
        if out.as_slice() != expected.as_bytes() {
            failures += 1;
            if failures <= 30 {
                eprintln!(
                    "line {}: decode({:?}) = {:?}, want {:?}",
                    line_index + 1,
                    String::from_utf8_lossy(input),
                    String::from_utf8_lossy(&out),
                    expected
                );
            }
        }
    }
    assert!(total >= 3000);
    assert_eq!(failures, 0, "{failures} unescape failures");
}
