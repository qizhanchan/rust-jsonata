#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Deep values must work on small (2 MiB) thread stacks in debug builds.

use jsonata_value::{ArrFlags, Store, Val, decode, encode, equal};

fn in_stack<F: FnOnce() + Send + 'static>(size: usize, f: F) {
    std::thread::Builder::new()
        .stack_size(size)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("thread panicked");
}

fn in_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    in_stack(2 * 1024 * 1024, f);
}

#[test]
fn decode_encode_equal_depth_1000_on_2mb_stack() {
    in_small_stack(|| {
        let mut store = Store::new(0);
        let deep = format!("{}1{}", "[".repeat(1000), "]".repeat(1000));
        let v = decode(&mut store, deep.as_bytes()).expect("decode depth 1000");
        let mut out = Vec::new();
        encode(&store, v, &mut out);
        assert_eq!(out.len(), 2001);
        assert!(equal(&store, v, v));

        let too_deep = format!("{}1{}", "[".repeat(1001), "]".repeat(1001));
        let err = decode(&mut store, too_deep.as_bytes()).expect_err("depth 1001");
        assert_eq!(err.code.as_str(), "U1003");
    });
}

#[test]
fn decode_object_depth_1000_on_2mb_stack() {
    in_small_stack(|| {
        let mut store = Store::new(0);
        let deep = format!("{}1{}", r#"{"a":"#.repeat(1000), "}".repeat(1000));
        let v = decode(&mut store, deep.as_bytes()).expect("decode depth 1000");
        let mut out = Vec::new();
        encode(&store, v, &mut out);
        assert_eq!(out.len(), 6001);
        assert!(equal(&store, v, v));
    });
}

#[test]
fn built_depth_1000_encode_equal_on_2mb_stack() {
    in_small_stack(|| {
        let mut store = Store::new(0);
        let mut v = Val::Int(1);
        for _ in 0..1000 {
            v = store.put_arr(&[v], ArrFlags::EMPTY).expect("put_arr");
        }
        let mut out = Vec::new();
        encode(&store, v, &mut out);
        assert!(equal(&store, v, v));
    });
}

#[test]
fn decode_max_depth_on_256kb_stack() {
    in_stack(256 * 1024, || {
        let mut store = Store::new(0);
        let arrays = format!("{}1{}", "[".repeat(1000), "]".repeat(1000));
        decode(&mut store, arrays.as_bytes()).expect("decode arrays depth 1000");
        let mut store = Store::new(0);
        let objects = format!("{}1{}", r#"{"a":"#.repeat(1000), "}".repeat(1000));
        decode(&mut store, objects.as_bytes()).expect("decode objects depth 1000");
    });
}
