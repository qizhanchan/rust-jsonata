//! Sequence and result-mark behaviour, with expected outputs captured from
//! the reference jsonata-js implementation (singleton, empty and flag cases).

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]

use jsonata::{Options, Session, compile};
use jsonata_value::{Store, decode, equal};

const CASES: &str = include_str!("data/sequence_marks.tsv");

#[test]
fn marks_match_reference() {
    let mut session = Session::new();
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
        let out = expr
            .eval_json(&mut session, data.as_bytes(), &Options::default())
            .unwrap_or_else(|err| panic!("case {index} {expr_src} failed: {err}"));
        if want == "-" {
            assert!(
                out.is_none(),
                "case {index} {expr_src} expected undefined, got {:?}",
                out.map(String::from_utf8_lossy)
            );
        } else {
            let got = out.unwrap_or_else(|| {
                panic!("case {index} {expr_src} expected {want}, got undefined")
            });
            let mut store = Store::new(0);
            let want_val = decode(&mut store, want.as_bytes()).expect("decode expected JSON");
            let got_val = decode(&mut store, got).expect("decode actual JSON");
            assert!(
                equal(&store, got_val, want_val),
                "case {index} {expr_src} data {data} expected {want}, got {}",
                String::from_utf8_lossy(got)
            );
        }
        count += 1;
    }
    assert!(count > 200, "expected reference table, got {count} cases");
}
