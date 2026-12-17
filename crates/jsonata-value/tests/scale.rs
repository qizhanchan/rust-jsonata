#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Scale and linearity tests, plus an ignored throughput report.

use std::hint::black_box;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use jsonata_value::{Store, decode, encode, parse_number};

fn gen_object(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n * 24 + 2);
    out.push(b'{');
    for i in 0..n {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"\"k");
        out.extend_from_slice(i.to_string().as_bytes());
        out.extend_from_slice(b"\":");
        out.extend_from_slice((i % 1000).to_string().as_bytes());
    }
    out.push(b'}');
    out
}

fn gen_array(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n * 2 + 2);
    out.push(b'[');
    for i in 0..n {
        if i > 0 {
            out.push(b',');
        }
        out.push(b'1');
    }
    out.push(b']');
    out
}

fn gen_string(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n + 2);
    out.push(b'"');
    out.resize(n + 1, b'a');
    out.push(b'"');
    out
}

fn time_decode(data: &[u8], runs: usize) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..runs {
        let mut store = Store::new(0);
        let start = Instant::now();
        let v = decode(&mut store, data).expect("decode");
        let elapsed = start.elapsed();
        black_box(v);
        drop(store);
        if elapsed < best {
            best = elapsed;
        }
    }
    best
}

fn time_parse_number(text: &[u8], runs: usize) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..runs {
        let mut store = Store::new(0);
        let start = Instant::now();
        let v = parse_number(&mut store, text).expect("parse_number");
        let elapsed = start.elapsed();
        black_box(v);
        drop(store);
        if elapsed < best {
            best = elapsed;
        }
    }
    best
}

fn assert_linear(name: &str, small: Duration, large: Duration) {
    let s = small.as_secs_f64();
    let l = large.as_secs_f64();
    let ratio = if s > 0.0 { l / s } else { 1.0 };
    eprintln!(
        "{name}: n={:.3} ms 4n={:.3} ms ratio={ratio:.2}",
        s * 1e3,
        l * 1e3
    );
    assert!(
        ratio < 10.0,
        "{name}: 4n took {ratio:.2}x the time of n (small {s:.4}s, large {l:.4}s)"
    );
}

#[test]
fn scale_object_linear() {
    let small = gen_object(10_000);
    let large = gen_object(40_000);
    let ts = time_decode(&small, 3);
    let tl = time_decode(&large, 3);
    assert_linear("object", ts, tl);
}

#[test]
fn scale_array_linear() {
    let small = gen_array(250_000);
    let large = gen_array(1_000_000);
    let ts = time_decode(&small, 3);
    let tl = time_decode(&large, 3);
    assert_linear("array", ts, tl);
}

#[test]
fn scale_string_linear() {
    let small = gen_string(2_500_000);
    let large = gen_string(10_000_000);
    let ts = time_decode(&small, 3);
    let tl = time_decode(&large, 3);
    assert_linear("string", ts, tl);
}

#[test]
fn scale_long_digits_linear() {
    let small = format!("1.{}", "2".repeat(50_000));
    let large = format!("1.{}", "2".repeat(200_000));
    let ts = time_parse_number(small.as_bytes(), 3);
    let tl = time_parse_number(large.as_bytes(), 3);
    assert_linear("long digits", ts, tl);
}

fn dataset_files() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/suite/datasets");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("datasets dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    files
}

fn measure_throughput(documents: &[Vec<u8>], iterations: usize) -> (f64, f64, usize) {
    let total_bytes: usize = documents.iter().map(Vec::len).sum();
    // Warm up pools.
    let mut store = Store::new(0);
    let mut out = Vec::new();
    for doc in documents {
        store.reset();
        let v = decode(&mut store, doc).unwrap();
        out.clear();
        encode(&store, v, &mut out);
    }

    let mut decode_best = Duration::MAX;
    let mut encode_best = Duration::MAX;
    for _ in 0..3 {
        let start = Instant::now();
        for _ in 0..iterations {
            for doc in documents {
                store.reset();
                let v = decode(&mut store, doc).unwrap();
                black_box(v);
            }
        }
        decode_best = decode_best.min(start.elapsed());

        let start = Instant::now();
        for _ in 0..iterations {
            for doc in documents {
                store.reset();
                let v = decode(&mut store, doc).unwrap();
                out.clear();
                encode(&store, v, &mut out);
                black_box(out.len());
            }
        }
        encode_best = encode_best.min(start.elapsed());
    }
    let bytes = (total_bytes * iterations) as f64;
    let decode_mbps = bytes / decode_best.as_secs_f64() / (1024.0 * 1024.0);
    let encode_mbps = bytes / encode_best.as_secs_f64() / (1024.0 * 1024.0);
    (decode_mbps, encode_mbps, total_bytes)
}

#[test]
#[ignore = "timing report; run with --release --ignored --nocapture"]
fn throughput_report() {
    let docs: Vec<Vec<u8>> = dataset_files()
        .into_iter()
        .map(|p| std::fs::read(p).expect("read dataset"))
        .collect();
    let (d, e, bytes) = measure_throughput(&docs, 200);
    eprintln!(
        "datasets: {} files, {bytes} bytes: decode {d:.1} MB/s, encode {e:.1} MB/s",
        docs.len()
    );

    let large = gen_string(10_000_000);
    let (d, e, bytes) = measure_throughput(std::slice::from_ref(&large), 3);
    eprintln!("generated string doc: {bytes} bytes: decode {d:.1} MB/s, encode {e:.1} MB/s");
}

#[test]
#[ignore = "timing report; run with --release --ignored --nocapture"]
fn release_scale_timings() {
    let obj = gen_object(40_000);
    let arr = gen_array(1_000_000);
    let s = gen_string(10_000_000);
    for (name, data) in [
        ("object 40k", &obj),
        ("array 1M", &arr),
        ("string 10MB", &s),
    ] {
        let d = time_decode(data, 5);
        let mut store = Store::new(0);
        let v = decode(&mut store, data).unwrap();
        let mut out = Vec::with_capacity(data.len() + 16);
        let start = Instant::now();
        encode(&store, v, &mut out);
        let enc = start.elapsed();
        eprintln!(
            "{name}: decode {:.2} ms, encode {:.2} ms ({} bytes -> {} bytes)",
            d.as_secs_f64() * 1e3,
            enc.as_secs_f64() * 1e3,
            data.len(),
            out.len()
        );
    }
}
