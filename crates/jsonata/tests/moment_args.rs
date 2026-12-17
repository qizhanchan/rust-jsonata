//! `$moment` argument handling, with expected values captured from moment
//! 2.29.4 in node (TZ=UTC, fixed clock).

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]

use jsonata::{Options, Session, compile};
use jsonata_value::{Store, decode, equal};

const CASES: &str = include_str!("data/moment_args.tsv");
const NOW_MS: i64 = 1_800_000_000_123i64;

#[test]
fn moment_argument_table() {
    let mut session = Session::new();
    let opts = Options {
        now_ms: Some(NOW_MS),
        ..Options::default()
    };
    let mut count = 0usize;
    for (index, line) in CASES.lines().enumerate() {
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('\t');
        let expr_src = parts.next().expect("expr column");
        let data = parts.next().expect("data column");
        let want = parts.next().expect("want column");
        let expr = compile(expr_src.as_bytes()).expect("compile");
        let got = expr
            .eval_json(&mut session, data.as_bytes(), &opts)
            .unwrap_or_else(|err| panic!("case {index} {data} failed: {err}"))
            .unwrap_or_else(|| panic!("case {index} {data} returned undefined"));
        let mut store = Store::new(0);
        let want_val = decode(&mut store, want.as_bytes()).expect("decode expected JSON");
        let got_val = decode(&mut store, got).expect("decode actual JSON");
        assert!(
            equal(&store, got_val, want_val),
            "case {index} {data} expected {want}, got {}",
            String::from_utf8_lossy(got)
        );
        count += 1;
    }
    assert!(count >= 100, "expected moment argument table, got {count}");
}
