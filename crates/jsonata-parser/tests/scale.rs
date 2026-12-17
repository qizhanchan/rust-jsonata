//! Parsing scale tests comparing linear sizes.

use std::time::Instant;

use jsonata_parser::parse;

fn time_parse(expr: &[u8]) -> std::time::Duration {
    let start = Instant::now();
    let result = parse(expr);
    let elapsed = start.elapsed();
    assert!(result.is_ok());
    elapsed
}

fn check_linear(name: &str, small: Vec<u8>, large: Vec<u8>, ratio_bound: f64) {
    // Warm up so allocator behavior does not dominate the comparison.
    let _ = parse(&small);
    let t1 = time_parse(&small);
    let t4 = time_parse(&large);
    let ratio = t4.as_secs_f64() / t1.as_secs_f64().max(1e-6);
    eprintln!(
        "{name}: n={} {:?}, 4n={} {:?}, ratio={ratio:.2}",
        small.len(),
        t1,
        large.len(),
        t4
    );
    assert!(
        ratio < ratio_bound,
        "{name}: scaling ratio {ratio:.2} exceeded {ratio_bound}"
    );
}

fn long_array(n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(b'[');
    for i in 0..n {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"1");
    }
    out.push(b']');
    out
}

fn long_chain(n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..n {
        if i > 0 {
            out.extend_from_slice(b"+1");
        } else {
            out.extend_from_slice(b"1");
        }
    }
    out
}

fn long_path(n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for i in 0..n {
        if i > 0 {
            out.push(b'.');
        }
        out.push(b'a');
    }
    out
}

fn distinct_names(n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(b'[');
    for i in 0..n {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(format!("name{i}").as_bytes());
    }
    out.push(b']');
    out
}

#[test]
fn scale_is_linear() {
    check_linear("array", long_array(2_000), long_array(8_000), 8.0);
    check_linear("chain", long_chain(2_000), long_chain(8_000), 8.0);
    check_linear("path", long_path(2_000), long_path(8_000), 8.0);
    check_linear("names", distinct_names(1_000), distinct_names(4_000), 8.0);
}

#[test]
#[ignore]
fn scale_one_megabyte_release() {
    let _ = parse(&long_array(200));
    for (name, expr) in [
        ("array", long_array(500_001)),
        ("chain", long_chain(500_001)),
        ("path", long_path(500_001)),
        ("names", distinct_names(100_000)),
    ] {
        let start = Instant::now();
        let result = parse(&expr);
        let elapsed = start.elapsed();
        eprintln!(
            "{name}: {} bytes ({:.2} MB) parsed in {:?}, ok={}",
            expr.len(),
            expr.len() as f64 / (1024.0 * 1024.0),
            elapsed,
            result.is_ok()
        );
    }
}
