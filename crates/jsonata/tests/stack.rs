//! Deep recursion must report errors rather than overflow a 2 MiB stack.

#![allow(
    clippy::result_large_err,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]
use jsonata::{ErrorCode, Options, Session, compile};

fn run_on_stack(
    stack_size: usize,
    src: &'static [u8],
    data: Vec<u8>,
    opts: Options<'static>,
) -> Result<Option<Vec<u8>>, ErrorCode> {
    let expr = compile(src).expect("compile");
    let handle = std::thread::Builder::new()
        .stack_size(stack_size)
        .spawn(move || {
            let mut session = Session::new();
            expr.eval_json(&mut session, &data, &opts)
                .map(|o| o.map(<[u8]>::to_vec))
                .map_err(|e| e.code)
        })
        .expect("spawn");
    handle.join().expect("join")
}

fn run_on_small_stack(
    src: &'static [u8],
    data: &'static [u8],
    opts: Options<'static>,
) -> Result<Option<Vec<u8>>, ErrorCode> {
    run_on_stack(2 * 1024 * 1024, src, data.to_vec(), opts)
}

#[test]
fn deep_recursion_on_two_mib_stack() {
    let opts = Options {
        max_depth: 10_000,
        time_limit_ms: 5_000,
        ..Options::default()
    };
    let out = run_on_small_stack(
        br#"($f := function($n){ $n = 0 ? 0 : 1 + $f($n - 1) }; $f(500))"#,
        b"{}",
        opts,
    )
    .expect("evaluate");
    assert_eq!(out.as_deref(), Some(&b"500"[..]));

    let opts = Options {
        max_depth: 1_000_000_000,
        time_limit_ms: 5_000,
        ..Options::default()
    };
    let err = run_on_small_stack(
        br#"($f := function($n){ $map([1,2], $f) }; $f(1))"#,
        b"{}",
        opts,
    )
    .expect_err("depth guard");
    assert_eq!(err, ErrorCode::D1011);

    let out = run_on_small_stack(
        br#"($f := function($n){ $n = 0 ? true : $g($n - 1) }; $g := function($n){ $n = 0 ? false : $f($n - 1) }; $f(2000))"#,
        b"{}",
        opts,
    )
    .expect("tail recursion");
    assert_eq!(out.as_deref(), Some(&b"true"[..]));
}

#[test]
fn deep_values_on_two_mib_stack() {
    let opts = Options {
        max_depth: 10_000,
        time_limit_ms: 5_000,
        ..Options::default()
    };
    let expr = compile(b"$count(**)").expect("compile");
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let depth = 900usize;
            let mut data = Vec::new();
            data.extend(std::iter::repeat_n(b'[', depth));
            data.extend_from_slice(b"1");
            data.extend(std::iter::repeat_n(b']', depth));
            let mut session = Session::new();
            expr.eval_json(&mut session, &data, &opts)
                .map(|o| o.map(<[u8]>::to_vec))
                .map_err(|e| e.code)
        })
        .expect("spawn");
    let out = handle.join().expect("join").expect("evaluate");
    assert_eq!(out.as_deref(), Some(&b"1"[..]));

    // Encoding and materializing a deeply nested value must also fit.
    let expr = compile(b"$").expect("compile");
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let depth = 900usize;
            let mut data = Vec::new();
            data.extend(std::iter::repeat_n(b'[', depth));
            data.extend_from_slice(b"1");
            data.extend(std::iter::repeat_n(b']', depth));
            let mut session = Session::new();
            expr.eval_json(&mut session, &data, &opts)
                .map(|o| o.map(|b| b.len()))
                .map_err(|e| e.code)
        })
        .expect("spawn");
    let out = handle.join().expect("join").expect("evaluate");
    assert!(out.is_some());
}

#[test]
fn max_depth_value_on_256kb_stack() {
    let opts = Options {
        max_depth: 10_000,
        time_limit_ms: 5_000,
        ..Options::default()
    };
    let depth = 1000usize;
    let mut data = Vec::new();
    for _ in 0..depth {
        data.extend_from_slice(br#"{"a":"#);
    }
    data.push(b'1');
    data.extend(std::iter::repeat_n(b'}', depth));
    let out = run_on_stack(256 * 1024, b"$", data, opts).expect("evaluate deep value");
    assert!(out.is_some());
}

#[test]
fn deep_recursion_on_256kb_stack() {
    let opts = Options {
        max_depth: 10_000,
        time_limit_ms: 5_000,
        ..Options::default()
    };
    let out = run_on_stack(
        256 * 1024,
        br#"($f := function($n){ $n = 0 ? 0 : 1 + $f($n - 1) }; $f(500))"#,
        b"{}".to_vec(),
        opts,
    )
    .expect("evaluate");
    assert_eq!(out.as_deref(), Some(&b"500"[..]));

    let opts = Options {
        max_depth: 1_000_000_000,
        time_limit_ms: 5_000,
        ..Options::default()
    };
    let err = run_on_stack(
        256 * 1024,
        br#"($f := function($n){ $map([1,2], $f) }; $f(1))"#,
        b"{}".to_vec(),
        opts,
    )
    .expect_err("depth guard");
    assert_eq!(err, ErrorCode::D1011);
}
