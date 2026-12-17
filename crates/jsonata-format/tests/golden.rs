#![forbid(unsafe_code)]
//! Golden format suites from `testdata/format/*.jsonl`.

use std::fs;
use std::path::PathBuf;

use jsonata_format::{
    NumberOptions, format_datetime, format_integer, format_number, parse_datetime, parse_integer,
};
use jsonata_value::{Store, Val, append_number, parse_number};

fn data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/format")
        .join(name)
}

fn json_str(v: &serde_json::Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(str::to_string)
}

fn parse_golden_val(store: &mut Store, text: &str) -> Result<Val, String> {
    match text {
        "NaN" => Ok(Val::Num(f64::NAN)),
        "Infinity" => Ok(Val::Num(f64::INFINITY)),
        "-Infinity" => Ok(Val::Num(f64::NEG_INFINITY)),
        _ => parse_number(store, text.as_bytes()).map_err(|e| e.code_str().to_string()),
    }
}

fn val_string(store: &Store, v: Val) -> Vec<u8> {
    match v {
        Val::Num(f) if f.is_nan() => b"NaN".to_vec(),
        Val::Num(f) if f.is_infinite() && f > 0.0 => b"Infinity".to_vec(),
        Val::Num(f) if f.is_infinite() => b"-Infinity".to_vec(),
        Val::Int(x) => x.to_string().into_bytes(),
        Val::Big(s) | Val::Str(s) => store.bytes(s).to_vec(),
        _ => {
            let mut out = Vec::new();
            append_number(store, v, &mut out);
            out
        }
    }
}

fn apply_options(opts: &mut NumberOptions, map: &serde_json::Map<String, serde_json::Value>) {
    for (k, v) in map {
        let Some(val) = v.as_str() else { continue };
        match k.as_str() {
            "decimal-separator" => opts.decimal_separator = val.to_string(),
            "grouping-separator" => opts.grouping_separator = val.to_string(),
            "exponent-separator" => opts.exponent_separator = val.to_string(),
            "infinity" => opts.infinity = val.to_string(),
            "minus-sign" => opts.minus_sign = val.to_string(),
            "NaN" => opts.nan = val.to_string(),
            "percent" => opts.percent = val.to_string(),
            "per-mille" => opts.per_mille = val.to_string(),
            "zero-digit" => opts.zero_digit = val.to_string(),
            "digit" => opts.digit = val.to_string(),
            "pattern-separator" => opts.pattern_separator = val.to_string(),
            _ => {}
        }
    }
}

#[test]
fn numbers_jsonl() {
    let data = fs::read_to_string(data_path("numbers.jsonl")).expect("read numbers golden");
    let mut total = 0usize;
    let mut failures = 0usize;
    let mut report = String::new();
    for (ln, line) in data.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let Ok(tc) = serde_json::from_str::<serde_json::Value>(line) else {
            report.push_str(&format!("line {}: bad JSON\n", ln + 1));
            failures += 1;
            continue;
        };
        total += 1;
        let kind = json_str(&tc, "k").unwrap_or_default();
        let p = json_str(&tc, "p").unwrap_or_default();
        let expected_err = json_str(&tc, "e").unwrap_or_default();
        let expected_r = json_str(&tc, "r").unwrap_or_default();
        let mut store = Store::new(0);
        let mut out = Vec::new();
        let got: Result<Vec<u8>, String> = match kind.as_str() {
            "fn" => {
                let vtext = json_str(&tc, "v").unwrap_or_default();
                match parse_golden_val(&mut store, &vtext) {
                    Ok(v) => {
                        let mut opts = NumberOptions::default();
                        if let Some(serde_json::Value::Object(map)) = tc.get("o") {
                            apply_options(&mut opts, map);
                        }
                        match format_number(&store, v, p.as_bytes(), &opts, &mut out) {
                            Ok(()) => Ok(out),
                            Err(e) => Err(e.code.to_string()),
                        }
                    }
                    Err(e) => Err(e),
                }
            }
            "fi" => {
                let vtext = json_str(&tc, "v").unwrap_or_default();
                match parse_golden_val(&mut store, &vtext) {
                    Ok(v) => match format_integer(&store, v, p.as_bytes(), &mut out) {
                        Ok(()) => Ok(out),
                        Err(e) => Err(e.code.to_string()),
                    },
                    Err(e) => Err(e),
                }
            }
            "pi" => {
                let stext = json_str(&tc, "s").unwrap_or_default();
                match parse_integer(&mut store, stext.as_bytes(), p.as_bytes()) {
                    Ok(v) => Ok(val_string(&store, v)),
                    Err(e) => Err(e.code.to_string()),
                }
            }
            _ => Err("unknown kind".to_string()),
        };
        let ok = if !expected_err.is_empty() {
            matches!(&got, Err(e) if *e == expected_err)
        } else {
            matches!(&got, Ok(bytes) if bytes.as_slice() == expected_r.as_bytes())
        };
        if !ok {
            failures += 1;
            if failures <= 30 {
                let got_desc = match &got {
                    Ok(b) => String::from_utf8_lossy(b).into_owned(),
                    Err(e) => format!("ERR {e}"),
                };
                report.push_str(&format!(
                    "line {}: {kind} p={p:?} got={got_desc:?} want={expected_err:?}/{expected_r:?}\n",
                    ln + 1
                ));
            }
        }
    }
    assert!(total >= 5720, "numbers golden total {total}");
    assert!(
        failures == 0,
        "numbers golden: {failures} failures\n{report}"
    );
}

#[test]
fn datetime_jsonl() {
    let data = fs::read_to_string(data_path("datetime.jsonl")).expect("read datetime golden");
    let mut total = 0usize;
    let mut failures = 0usize;
    let mut report = String::new();
    for (ln, line) in data.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let Ok(tc) = serde_json::from_str::<serde_json::Value>(line) else {
            report.push_str(&format!("line {}: bad JSON\n", ln + 1));
            failures += 1;
            continue;
        };
        total += 1;
        let kind = json_str(&tc, "k").unwrap_or_default();
        let p = json_str(&tc, "p").unwrap_or_default();
        let expected_err = json_str(&tc, "e").unwrap_or_default();
        let expected_r = json_str(&tc, "r").unwrap_or_default();
        let out = Vec::new();
        match kind.as_str() {
            "df" => {
                let ms = json_str(&tc, "ms")
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                let tz_str = json_str(&tc, "tz");
                let pic = if p.is_empty() {
                    None
                } else {
                    Some(p.as_bytes())
                };
                let tz = if tz_str.as_deref().is_none_or(str::is_empty) {
                    None
                } else {
                    tz_str.as_deref().map(str::as_bytes)
                };
                let mut out = out;
                let got = match format_datetime(ms, pic, tz, &mut out) {
                    Ok(()) => Ok(out),
                    Err(e) => Err(e.code.to_string()),
                };
                let ok = if !expected_err.is_empty() {
                    matches!(&got, Err(e) if *e == expected_err)
                } else {
                    matches!(&got, Ok(bytes) if bytes.as_slice() == expected_r.as_bytes())
                };
                if !ok {
                    failures += 1;
                    if failures <= 30 {
                        let got_desc = match &got {
                            Ok(b) => String::from_utf8_lossy(b).into_owned(),
                            Err(e) => format!("ERR {e}"),
                        };
                        report.push_str(&format!(
                            "line {}: df ms={ms} p={p:?} tz={tz_str:?} got={got_desc:?} want={expected_err:?}/{expected_r:?}\n",
                            ln + 1
                        ));
                    }
                }
            }
            "dp" => {
                let s = json_str(&tc, "s").unwrap_or_default();
                let now = json_str(&tc, "now")
                    .and_then(|x| x.parse::<i64>().ok())
                    .unwrap_or(0);
                let pic = if p.is_empty() {
                    None
                } else {
                    Some(p.as_bytes())
                };
                let got = parse_datetime(s.as_bytes(), pic, now);
                let u = tc.get("u").and_then(|x| x.as_bool()).unwrap_or(false);
                let nan = tc.get("nan").and_then(|x| x.as_bool()).unwrap_or(false);
                let ok = if !expected_err.is_empty() {
                    matches!(&got, Err(e) if e.code == expected_err)
                } else if u || nan {
                    matches!(&got, Ok(None))
                } else {
                    match &got {
                        Ok(Some(ms)) => *ms == expected_r.parse::<i64>().unwrap_or(i64::MIN),
                        _ => false,
                    }
                };
                if !ok {
                    failures += 1;
                    if failures <= 30 {
                        let got_desc = match &got {
                            Ok(Some(ms)) => ms.to_string(),
                            Ok(None) => "undefined".to_string(),
                            Err(e) => format!("ERR {}", e.code),
                        };
                        report.push_str(&format!(
                            "line {}: dp s={s:?} p={p:?} got={got_desc:?} want={expected_err:?}/{expected_r:?} u={u} nan={nan}\n",
                            ln + 1
                        ));
                    }
                }
            }
            _ => {
                failures += 1;
                report.push_str(&format!("line {}: unknown kind {kind}\n", ln + 1));
            }
        }
    }
    assert!(total >= 5218, "datetime golden total {total}");
    assert!(
        failures == 0,
        "datetime golden: {failures} failures\n{report}"
    );
}
