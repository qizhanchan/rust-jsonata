//! Allocation checks for typical rules and retained-buffer shrinking.

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]
use alloc_probe::CountingAlloc;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

use jsonata::{Globals, Options, Profile, Session, compile};
use jsonata_value::{Store, Val, decode};

fn text(store: &Store, v: Val) -> Vec<u8> {
    match v {
        Val::Str(s) => store.bytes(s).to_vec(),
        _ => Vec::new(),
    }
}

type BenchData = (Vec<Vec<u8>>, Vec<(usize, Vec<u8>)>, Vec<u8>);

fn bench_data() -> BenchData {
    let rules_json = include_str!("../../../tools/bench/data/rules.json");
    let mut st = Store::new(0);
    let root = decode(&mut st, rules_json.as_bytes()).expect("rules JSON");
    let mut rules = Vec::new();
    for item in st.arr_slice(root).to_vec() {
        let text_val = st.obj_get(item, b"text").unwrap_or(Val::Undef);
        rules.push(text(&st, text_val));
    }
    let cases_raw = include_str!("../../../tools/bench/data/cases.jsonl");
    let mut cases = Vec::new();
    for line in cases_raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut cs = Store::new(0);
        let lr = decode(&mut cs, line.as_bytes()).expect("case JSON");
        let r = match cs.obj_get(lr, b"r") {
            Some(Val::Int(n)) => n as usize,
            _ => 0,
        };
        let data = match cs.obj_get(lr, b"data") {
            Some(Val::Str(s)) => cs.bytes(s).to_vec(),
            _ => Vec::new(),
        };
        cases.push((r, data));
    }
    let table = include_str!("../../../tools/bench/data/bindings/regions_map.json")
        .as_bytes()
        .to_vec();
    (rules, cases, table)
}

#[test]
fn steady_state_rules_allocate_nothing() {
    let (rules, cases, table) = bench_data();
    let exprs: Vec<_> = rules
        .iter()
        .map(|r| compile(r).expect("compile rule"))
        .collect();
    // Eleven representative rule/case pairs covering all five rules
    // (including the table-using `order` and `small-with-table` rules) and a
    // range of input sizes.
    let globals =
        Globals::from_pairs([(b"regions_map".as_slice(), table.as_slice())]).expect("load globals");
    let selected = [0usize, 1, 2, 3, 6, 10, 12, 14, 16, 17, 18];
    let opts = Options {
        now_ms: Some(1_800_000_000_123),
        profile: Profile::Decimal,
        globals: Some(&globals),
        ..Options::default()
    };
    let mut session = Session::new();
    for _ in 0..2 {
        for &ci in &selected {
            let (ri, data) = &cases[ci];
            let _ = exprs[*ri]
                .eval_json(&mut session, data, &opts)
                .expect("warm-up evaluation");
        }
    }
    for &ci in &selected {
        let (ri, data) = &cases[ci];
        let (res, allocations) = alloc_probe::count(|| {
            exprs[*ri]
                .eval_json(&mut session, data, &opts)
                .map(|o| o.map(<[u8]>::len))
                .map_err(|e| e.code)
        });
        assert_eq!(
            allocations,
            0,
            "rule {} case {ci} allocated {allocations}",
            rules[*ri].len()
        );
        assert!(res.is_ok());
    }
}

#[test]
fn retained_buffers_are_released_above_threshold() {
    let expr = compile(b"$count([1..200000])").expect("compile");
    let opts = Options::default();
    let mut session = Session::new();
    session.set_retained_bytes(64 * 1024 * 1024);
    let res = expr.eval_json(&mut session, b"", &opts).expect("evaluate");
    assert_eq!(res, Some(&b"200000"[..]));
    assert!(
        session.retained_bytes() > 4096,
        "large evaluation should retain buffers ({} bytes)",
        session.retained_bytes()
    );
    session.set_retained_bytes(4096);
    let res = expr.eval_json(&mut session, b"", &opts).expect("evaluate");
    assert_eq!(res, Some(&b"200000"[..]));
    assert!(
        session.retained_bytes() <= 4096,
        "buffers above threshold retained: {}",
        session.retained_bytes()
    );
}
