//! Golden cases for the extension profile (`testdata/ext/*.jsonl`).

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]

use jsonata::{ErrorValue, Options, Profile, Session, compile};
use jsonata_value::{Store, Val, decode};

const MOMENT_EXT: &str = include_str!("../../../testdata/ext/moment_ext.jsonl");
const DECIMAL_SUM: &str = include_str!("../../../testdata/ext/decimal_sum.jsonl");

fn field_str(store: &Store, obj: Val, key: &[u8]) -> Option<Vec<u8>> {
    match store.obj_get(obj, key) {
        Some(Val::Str(s)) => Some(store.bytes(s).to_vec()),
        _ => None,
    }
}

fn field_i64(store: &Store, obj: Val, key: &[u8]) -> Option<i64> {
    match store.obj_get(obj, key) {
        Some(Val::Int(n)) => Some(n),
        Some(Val::Num(f)) => Some(f as i64),
        _ => None,
    }
}

fn run_golden(name: &str, text: &str, profile: Profile) {
    let mut session = Session::new();
    let mut count = 0usize;
    for (line_no, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut store = Store::new(0);
        let root = decode(&mut store, line.as_bytes())
            .unwrap_or_else(|err| panic!("{name}:{} decode: {err}", line_no + 1));
        let expr_bytes = field_str(&store, root, b"expr")
            .unwrap_or_else(|| panic!("{name}:{} missing expr", line_no + 1));
        let now = field_i64(&store, root, b"now").unwrap_or(0);
        let expr = compile(&expr_bytes)
            .unwrap_or_else(|err| panic!("{name}:{} compile: {err}", line_no + 1));
        let input = field_str(&store, root, b"data").unwrap_or_default();
        let opts = Options {
            now_ms: Some(now),
            profile,
            ..Options::default()
        };
        let result = expr.eval_json(&mut session, &input, &opts);
        let label = format!(
            "{name}:{} {}",
            line_no + 1,
            String::from_utf8_lossy(&expr_bytes)
        );
        if let Some(code) = field_str(&store, root, b"err_code") {
            let code = String::from_utf8_lossy(&code).into_owned();
            let err = match result {
                Err(err) => err,
                Ok(out) => panic!("{label}: expected error {code}, got {out:?}"),
            };
            assert_eq!(err.code.as_str(), code, "{label}");
            if let Some(token) = field_str(&store, root, b"err_token") {
                assert_eq!(
                    err.token,
                    Some(ErrorValue::String(token)),
                    "{label}: token mismatch"
                );
            }
            if let Some(pos) = field_i64(&store, root, b"err_pos") {
                assert_eq!(err.position, Some(pos as u32), "{label}: position mismatch");
            }
        } else if field_str(&store, root, b"undef").is_none()
            && store.obj_get(root, b"undef") == Some(Val::Bool(true))
        {
            assert!(result.is_ok(), "{label}: expected undefined, got error");
            assert!(
                result.unwrap_or(None).is_none(),
                "{label}: expected undefined"
            );
        } else {
            let want = field_str(&store, root, b"out")
                .unwrap_or_else(|| panic!("{label}: missing out/err_code/undef"));
            let got = result
                .unwrap_or_else(|err| panic!("{label}: unexpected error: {err}"))
                .unwrap_or_else(|| panic!("{label}: expected output, got undefined"));
            assert_eq!(
                String::from_utf8_lossy(got),
                String::from_utf8_lossy(&want),
                "{label}: output mismatch"
            );
        }
        count += 1;
    }
    assert_eq!(
        count,
        text.lines().filter(|l| !l.trim().is_empty()).count(),
        "{name}: case count"
    );
}

#[test]
fn moment_ext_golden() {
    run_golden("moment_ext", MOMENT_EXT, Profile::Standard);
}

#[test]
fn decimal_sum_golden() {
    run_golden("decimal_sum", DECIMAL_SUM, Profile::Decimal);
}
