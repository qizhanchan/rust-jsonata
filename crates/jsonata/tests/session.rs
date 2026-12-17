//! Public API behaviour: error phases, session reuse, fixed clock, poison.

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]
use jsonata::{Binding, ErrorCode, ErrorPhase, Options, Profile, Session, compile};

#[test]
fn empty_input_and_result_undefined() {
    let mut session = Session::new();
    let expr = compile(b"$").expect("compile");
    let out = expr
        .eval_json(&mut session, b"", &Options::default())
        .expect("evaluate");
    assert_eq!(out, None);
    let expr = compile(b"$exists(1)").expect("compile");
    assert_eq!(
        expr.eval_json(&mut session, b"", &Options::default())
            .expect("evaluate"),
        Some(&b"true"[..])
    );
}

#[test]
fn distinguishes_input_and_evaluation_errors_and_recovers() {
    let mut session = Session::new();
    let expr = compile(b"a + 1").expect("compile");
    let err = expr
        .eval_json(&mut session, b"{broken", &Options::default())
        .expect_err("input should fail");
    assert_eq!(err.code, ErrorCode::D2001);
    assert!(err.is_input_error());
    assert_eq!(err.phase(), ErrorPhase::Input);

    let err = expr
        .eval_json(&mut session, br#"{"a":"x"}"#, &Options::default())
        .expect_err("type error");
    assert_eq!(err.code, ErrorCode::T2001);
    assert_eq!(err.phase(), ErrorPhase::Evaluate);

    // The same session still works after an error.
    let out = expr
        .eval_json(&mut session, br#"{"a":1}"#, &Options::default())
        .expect("evaluate after error");
    assert_eq!(out, Some(&b"2"[..]));
}

#[test]
fn fixed_clock_bindings_profile_and_cache_are_reused() {
    let expr = compile(b"[$millis(), $now(), $x * 2, $sum([0.1, 0.2])]").expect("compile");
    let bindings = [Binding {
        name: b"x",
        json: b"21",
    }];
    let opts = Options {
        now_ms: Some(1_800_000_000_123),
        profile: Profile::Decimal,
        bindings: &bindings,
        ..Options::default()
    };
    let mut session = Session::new();
    let first = expr
        .eval_json(&mut session, b"", &opts)
        .expect("evaluate")
        .map(<[u8]>::to_vec);
    for _ in 0..5 {
        let again = expr
            .eval_json(&mut session, b"", &opts)
            .expect("evaluate")
            .map(<[u8]>::to_vec);
        assert_eq!(first, again);
    }
    let text = String::from_utf8(first.unwrap_or_default()).unwrap_or_default();
    assert!(text.contains("1800000000123"), "{text}");
    assert!(text.contains("42"), "{text}");
    assert!(text.contains("0.3"), "{text}");
}

#[test]
fn poison_mode_is_reusable() {
    let mut session = Session::new();
    session.set_poison(true);
    let exprs = [
        ("[1,2,3][$ > 1]", "[2,3]"),
        ("$filter([1,2,3], function($v){$v > 1})", "[2,3]"),
        ("(true ? 1 : $error('x'))", "1"),
        ("($f := function($x){$x + 1}; $f(2))", "3"),
        ("$sort([3,1,2])", "[1,2,3]"),
    ];
    for (src, want) in exprs {
        let expr = compile(src.as_bytes()).expect("compile");
        let out = expr
            .eval_json(&mut session, b"", &Options::default())
            .expect("evaluate")
            .map(<[u8]>::to_vec);
        assert_eq!(out.as_deref(), Some(want.as_bytes()), "{src}");
    }
    let err_expr = compile(b"$error('boom')").expect("compile");
    for _ in 0..2 {
        let err = err_expr
            .eval_json(&mut session, b"", &Options::default())
            .expect_err("error");
        assert_eq!(err.code, ErrorCode::D3137);
    }
    let ok_expr = compile(b"1 + 1").expect("compile");
    assert_eq!(
        ok_expr
            .eval_json(&mut session, b"", &Options::default())
            .expect("evaluate"),
        Some(&b"2"[..])
    );
}

#[test]
fn expr_is_send_sync_and_cheap_to_clone() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<jsonata::Expr>();
    let expr = compile(b"1").expect("compile");
    let cloned = expr.clone();
    let handle = std::thread::spawn(move || {
        let mut session = Session::new();
        cloned
            .eval_json(&mut session, b"", &Options::default())
            .map(|o| o.map(<[u8]>::to_vec))
    });
    let out = handle.join().expect("thread").expect("evaluate");
    assert_eq!(out.as_deref(), Some(&b"1"[..]));
}
