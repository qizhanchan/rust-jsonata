#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Steady-state allocation check.
//!
//! The crate forbids unsafe code, so an integration test cannot define a
//! `GlobalAlloc` counter. Instead this checks that every pool capacity and
//! data pointer (and the output buffer's capacity and pointer) is unchanged
//! across a warm `reset + decode + encode` cycle, which means no grow or
//! shrink/reallocation occurred.

use jsonata_value::{Store, Val, decode, encode, encode_pretty};

const DOC: &[u8] = br#"{"id":9007199254740993,"big":589084071224307838838,"n":1.2345678901234567,"s":"hello \ud800 \u4e2d\ud83d\ude00 \\ \" \n","a":[1,2.5,true,false,null,{"k":"v"}],"empty":{},"arr":[]}"#;

#[test]
fn warm_reset_decode_encode_does_not_reallocate() {
    let mut store = Store::new(0);
    let mut out = Vec::new();
    // Warm-up: grows all pools to the size needed for DOC.
    store.reset();
    let v = decode(&mut store, DOC).expect("decode warm-up");
    out.clear();
    encode(&store, v, &mut out);
    let expected = out.clone();

    store.reset();
    out.clear();
    let pools_before = store.pool_snapshot();
    let out_ptr_before = out.as_ptr();
    let out_cap_before = out.capacity();

    let v = decode(&mut store, DOC).expect("decode steady");
    out.clear();
    encode(&store, v, &mut out);

    assert_eq!(out, expected);
    assert_eq!(out.as_ptr(), out_ptr_before);
    assert_eq!(out.capacity(), out_cap_before);
    assert_eq!(store.pool_snapshot(), pools_before);

    // Pretty encoding only appends to the (already warm) output buffer.
    let mut pretty_store = Store::new(0);
    let pv = decode(&mut pretty_store, DOC).unwrap();
    let mut pretty_out = Vec::new();
    encode_pretty(&pretty_store, pv, &mut pretty_out);
    let pretty_cap = pretty_out.capacity();
    let pretty_ptr = pretty_out.as_ptr();
    pretty_store.reset();
    pretty_out.clear();
    let pv = decode(&mut pretty_store, DOC).unwrap();
    encode_pretty(&pretty_store, pv, &mut pretty_out);
    assert_eq!(pretty_out.as_ptr(), pretty_ptr);
    assert_eq!(pretty_out.capacity(), pretty_cap);
}

#[test]
fn warm_reset_decode_encode_large_object_does_not_reallocate() {
    let mut doc = Vec::new();
    doc.push(b'{');
    for i in 0..64 {
        if i > 0 {
            doc.push(b',');
        }
        doc.extend_from_slice(format!("\"key{i}\":[{}]", i).as_bytes());
    }
    doc.push(b'}');
    let mut store = Store::new(0);
    let mut out = Vec::new();
    store.reset();
    let v = decode(&mut store, &doc).unwrap();
    out.clear();
    encode(&store, v, &mut out);
    let expected = out.clone();

    store.reset();
    out.clear();
    let pools_before = store.pool_snapshot();
    let ptr = out.as_ptr();
    let cap = out.capacity();
    let v = decode(&mut store, &doc).unwrap();
    out.clear();
    encode(&store, v, &mut out);
    assert_eq!(out, expected);
    assert_eq!(out.as_ptr(), ptr);
    assert_eq!(out.capacity(), cap);
    assert_eq!(store.pool_snapshot(), pools_before);
}

#[test]
fn reusable_object_builder_clear_does_not_reallocate() {
    let mut store = Store::new(0);
    let mut builder = store.new_obj();
    let keys: Vec<Vec<u8>> = (0..64).map(|i| format!("key{i}").into_bytes()).collect();
    for (i, key) in keys.iter().enumerate() {
        builder.add(&mut store, key, Val::Int(i as i64)).unwrap();
    }
    let v = store.put_obj(&builder).unwrap();
    let mut out = Vec::new();
    encode(&store, v, &mut out);
    let expected = out.clone();
    let builder_retained = builder.retained_bytes();
    let entries_ptr = builder.entries().as_ptr() as usize;

    store.reset();
    out.clear();
    builder.clear();
    assert_eq!(builder.len(), 0);
    assert_eq!(builder.retained_bytes(), builder_retained);
    assert_eq!(builder.entries().as_ptr() as usize, entries_ptr);
    let pools_before = store.pool_snapshot();
    let out_ptr = out.as_ptr();
    let out_cap = out.capacity();

    for (i, key) in keys.iter().enumerate() {
        builder.add(&mut store, key, Val::Int(i as i64)).unwrap();
    }
    let v = store.put_obj(&builder).unwrap();
    out.clear();
    encode(&store, v, &mut out);

    assert_eq!(out, expected);
    assert_eq!(builder.retained_bytes(), builder_retained);
    assert_eq!(builder.entries().as_ptr() as usize, entries_ptr);
    assert_eq!(store.pool_snapshot(), pools_before);
    assert_eq!(out.as_ptr(), out_ptr);
    assert_eq!(out.capacity(), out_cap);
}
