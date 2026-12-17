#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Scratch accounting, retained capacity and shrink tests.

use jsonata_value::{ErrorCode, Store, Val, decode, encode};

#[test]
fn scratch_stacks_are_charged_to_limit() {
    // With a 100-byte limit the decoder can hold at most six scratch values
    // (6 * 16 = 96 bytes); it must fail with U1002 before reaching the
    // trailing syntax error.
    let mut s = Store::new(100);
    let bad = format!("[{}]", "1,".repeat(20));
    let err = decode(&mut s, bad.as_bytes()).expect_err("limit must trigger");
    assert_eq!(err.code, ErrorCode::Limit);
    assert_eq!(s.used_bytes(), 0);
}

#[test]
fn decode_at_exact_limit_counts_and_releases_scratch() {
    // Array of 1000 ones: final cost 1000*16 + 16 = 16016 bytes.
    let n = 1000usize;
    let arr_doc = format!("[{}]", vec!["1"; n].join(","));
    let exact = n * 16 + 16;
    let mut ok = Store::new(exact);
    let v = decode(&mut ok, arr_doc.as_bytes()).expect("exact array limit");
    assert!(matches!(v, Val::Arr(_)));
    assert_eq!(ok.used_bytes(), exact);

    let mut short = Store::new(exact - 1);
    let err = decode(&mut short, arr_doc.as_bytes()).expect_err("over array limit");
    assert_eq!(err.code, ErrorCode::Limit);
    assert_eq!(short.used_bytes(), 0);

    // Small object with 3 one-byte keys: 3 bytes + 3*32 entries + 20 rec.
    let obj_doc = br#"{"a":1,"b":2,"c":3}"#;
    let obj_exact = 3 + 3 * 32 + 20;
    let mut ok = Store::new(obj_exact);
    let v = decode(&mut ok, obj_doc).expect("exact object limit");
    assert!(matches!(v, Val::Obj(_)));
    assert_eq!(ok.used_bytes(), obj_exact);
    let mut short = Store::new(obj_exact - 1);
    let err = decode(&mut short, obj_doc).expect_err("over object limit");
    assert_eq!(err.code, ErrorCode::Limit);
    assert_eq!(short.used_bytes(), 0);

    // 17 one-byte keys: 17 bytes + 17*32 + 20 + 64 index slots * 4 = 837.
    let mut obj17 = Vec::from(&b"{"[..]);
    for i in 0..17u8 {
        if i > 0 {
            obj17.push(b',');
        }
        obj17.extend_from_slice(&[b'"', b'a' + i, b'"', b':', b'1']);
    }
    obj17.push(b'}');
    let exact17 = 17 + 17 * 32 + 20 + 64 * 4;
    let mut ok = Store::new(exact17);
    let v = decode(&mut ok, &obj17).expect("exact 17-key limit");
    assert!(matches!(v, Val::Obj(_)));
    assert_eq!(ok.used_bytes(), exact17);
    let mut short = Store::new(exact17 - 1);
    let err = decode(&mut short, &obj17).expect_err("over 17-key limit");
    assert_eq!(err.code, ErrorCode::Limit);
    assert_eq!(short.used_bytes(), 0);
}

#[test]
fn retained_bytes_and_shrink() {
    let mut s = Store::new(0);
    let mut doc = Vec::from(&b"{"[..]);
    for i in 0..2000 {
        if i > 0 {
            doc.push(b',');
        }
        doc.extend_from_slice(format!("\"k{i}\":[1,2,3,\"value\"]").as_bytes());
    }
    doc.push(b'}');
    let root = decode(&mut s, &doc).unwrap();
    let mut out = Vec::new();
    encode(&s, root, &mut out);
    s.reset();
    assert_eq!(s.used_bytes(), 0);
    let retained = s.retained_bytes();
    assert!(retained > 100_000, "retained={retained}");

    // At or above the current retained size: no-op.
    let snap = s.pool_snapshot();
    s.shrink(retained);
    assert_eq!(s.retained_bytes(), retained);
    assert_eq!(s.pool_snapshot(), snap);

    // Below retained: releases capacity to at most the requested threshold.
    let threshold = retained / 4;
    s.shrink(threshold);
    assert!(
        s.retained_bytes() <= threshold,
        "retained={}",
        s.retained_bytes()
    );
    let shrunk = s.retained_bytes();

    // Already at or below threshold: no-op.
    let snap = s.pool_snapshot();
    s.shrink(threshold.max(shrunk));
    assert_eq!(s.retained_bytes(), shrunk);
    assert_eq!(s.pool_snapshot(), snap);

    // Store remains usable after shrink.
    let v = decode(&mut s, br#"{"ok":[1,2,3]}"#).unwrap();
    let mut out = Vec::new();
    encode(&s, v, &mut out);
    assert_eq!(out, br#"{"ok":[1,2,3]}"#);
}
