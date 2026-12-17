//! Frozen values must behave exactly like local values.

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]

use jsonata::{Globals, Options, Session, compile};

const DATA: &str = r#"{
  "a":[1,2,3],
  "items":[{"id":1,"p":2.5,"tags":["x","y"]},{"id":2,"p":1,"tags":["z"]},{"id":3,"p":10,"tags":[]}],
  "obj":{"k":"v","n":1.5,"list":[1,2]},
  "objs":[{"x":1},{"y":2},{"x":3}],
  "single":[1],
  "empty":[],
  "nested":{"a":{"b":[1,2]}},
  "s":"héllo",
  "n":3,
  "t":true,
  "big":9007199254740993
}"#;

const TABLE: &[u8] = br#"{
  "k":[3,1,2],
  "o":{"a":1,"b":{"c":2}},
  "objs":[{"x":1},{"y":2}],
  "str":"hello",
  "empty":[],
  "single":[7]
}"#;

const EXPRS: &[&str] = &[
    "$",
    "$[]",
    "a",
    "a[]",
    "single",
    "single[]",
    "empty",
    "empty[]",
    "*",
    "*[]",
    "nested.*",
    "**",
    "**[0]",
    "**[]",
    "$append(a,[4])",
    "$append(single,[])",
    "$append(empty,[])",
    "$append($table.k,[0])",
    "$append([],$table.k)",
    "$sort($table.k)",
    "$sort(a)",
    "$reverse(a)",
    "$reverse($table.k)",
    "$shuffle(a)",
    "$distinct($table.k)",
    "$distinct([$table.k,$table.k])",
    "$zip($table.k,a)",
    "items^(p)",
    "items^(>p)",
    "items^(>p).id",
    "$table.k^($)",
    "items@$i.{\"id\":id,\"i\":$i}",
    "items#$n.{\"n\":$n,\"id\":id}",
    "items.tags.{\"t\":$,\"p\":%.id}",
    "items@$i.tags@$t.{\"i\":$i.id,\"t\":$t}",
    "$table.k#$n.{\"n\":$n,\"v\":$}",
    "$ ~> |$|{\"z\":1}|",
    "obj ~> |$|{\"extra\":n}|",
    "items ~> |$|{\"q\":p}|",
    "$table ~> |$|{\"tag\":true}|",
    "obj ~> |list|{},list|",
    "$merge(objs)",
    "$merge([obj,{\"z\":3}])",
    "$merge($table.objs)",
    "$merge([$table.o,obj])",
    "$spread(obj)",
    "$spread($table.o)",
    "$spread(objs)",
    "$spread([obj])",
    "$spread($table)",
    "$spread($table.empty)",
    "$spread($table.single)",
    "$spread($table.k)",
    "$string($)",
    "$string(obj)",
    "$string($table)",
    "$string($table.k)",
    "$string(empty)",
    "obj & \"!\"",
    "\"x\" & s",
    "$ = $",
    "obj = obj",
    "$table = $table",
    "a = [1,2,3]",
    "$table.o = obj",
    "$table.k in a",
    "$lookup($table,\"k\")",
    "$lookup([$table.o],\"b\")",
    "$lookup($table.objs,\"x\")",
    "$keys($table)",
    "$each($table.o,function($v,$k){$k})",
    "$map($table.k,function($v){$v*2})",
    "$filter($table.k,function($v){$v>1})",
    "$table.k[]",
    "$table.empty[]",
    "$table.single[]",
    "$map($table.single,function($v){$v})[]",
    "$filter($table.empty,function($v){true})[]",
    "$lookup($table.objs,\"x\")[]",
    "$type($table.k)",
    "$type($table.single)",
    "$type($table.empty)",
    "$count($table.empty)",
    "$exists($table.empty)",
    "$table.k.$string($)",
    "$table.k.($*2)",
    "$table.objs.x",
    "$table.single.$string($)",
    "$table.empty.$",
    "$table.k.{\"k\":$string($)}",
    "$table.objs.{\"x\":x}",
    "$table.k[$>1]",
    "$table.k[[0,2]]",
    "$table.k[0][]",
    "($sum := 1; $sum)",
];

type EvalError = (String, Option<u32>, Option<String>);
type EvalResult = Result<Option<Vec<u8>>, EvalError>;

fn eval_in(session: &mut Session, expr: &str, opts: &Options<'_>) -> EvalResult {
    let compiled = compile(expr.as_bytes()).expect("compile");
    compiled
        .eval_json(session, DATA.as_bytes(), opts)
        .map(|out| out.map(<[u8]>::to_vec))
        .map_err(|err| {
            (
                err.code.as_str().to_string(),
                err.position,
                err.token.map(|t| t.to_string()),
            )
        })
}

#[test]
fn frozen_input_matches_local_input() {
    let globals = Globals::from_pairs([(b"table".as_slice(), TABLE)]).expect("globals");
    let opts = Options {
        now_ms: Some(1_800_000_000_123),
        globals: Some(&globals),
        ..Options::default()
    };
    let mut local = Session::new();
    let mut frozen = Session::new();
    frozen.set_frozen_input(true);
    let mut successes = 0usize;
    for expr in EXPRS {
        let want = eval_in(&mut local, expr, &opts);
        let got = eval_in(&mut frozen, expr, &opts);
        assert_eq!(got, want, "expression {expr}");
        if got.is_ok() {
            successes += 1;
        }
    }
    assert!(
        successes >= EXPRS.len() - 2,
        "only {successes}/{} succeeded",
        EXPRS.len()
    );

    // Repeated evaluations keep the attached base and remain correct.
    for _ in 0..3 {
        assert_eq!(
            eval_in(&mut frozen, "$count($table.k) + $count(a)", &opts),
            Ok(Some(b"6".to_vec()))
        );
    }
}

#[test]
fn frozen_input_with_poison_matches_local() {
    let globals = Globals::from_pairs([(b"table".as_slice(), TABLE)]).expect("globals");
    let opts = Options {
        now_ms: Some(1_800_000_000_123),
        globals: Some(&globals),
        ..Options::default()
    };
    let mut local = Session::new();
    let mut frozen = Session::new();
    frozen.set_poison(true);
    frozen.set_frozen_input(true);
    for expr in [
        "$append($table.k,a)",
        "$table ~> |$|{\"tag\":true}|",
        "$string($)",
        "items@$i.{\"id\":id,\"i\":$i}",
    ] {
        assert_eq!(
            eval_in(&mut frozen, expr, &opts),
            eval_in(&mut local, expr, &opts),
            "{expr}"
        );
    }
}
