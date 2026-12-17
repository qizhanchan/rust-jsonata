#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Immutable base-store sharing and mutation isolation tests.

use std::sync::Arc;

use jsonata_value::{ArrFlags, FrozenStore, Store, Val, decode, encode, equal};

fn assert_send_sync<T: Send + Sync>() {}

fn encoded(store: &Store, v: Val) -> String {
    let mut out = Vec::new();
    encode(store, v, &mut out);
    String::from_utf8(out).unwrap()
}

#[test]
fn frozen_store_is_send_sync() {
    assert_send_sync::<FrozenStore>();
}

#[test]
fn frozen_base_reads_without_copying_and_mutations_stay_local() {
    let doc = br#"{"a":[1,2,{"s":"hello"}],"b":"world","big":589084071224307838838}"#;
    let mut origin = Store::new(0);
    let root = decode(&mut origin, doc).unwrap();
    let used = origin.used_bytes();
    let mut roots = [root];
    let frozen = Arc::new(origin.freeze(&mut roots).unwrap());
    assert_eq!(frozen.used_bytes(), used);
    let frozen_root = roots[0];

    let mut local = Store::new(0);
    local.set_base(Some(frozen.clone()));
    assert_eq!(local.used_bytes(), 0);
    assert_eq!(
        encoded(&local, frozen_root),
        String::from_utf8(doc.to_vec()).unwrap()
    );
    assert_eq!(local.depth(frozen_root), 3);
    assert_eq!(local.obj_len(frozen_root), 3);

    // Frozen array/string/object reads copy nothing.
    let arr = local.obj_get(frozen_root, b"a").unwrap();
    assert_eq!(local.arr_len(arr), 3);
    assert_eq!(local.arr_slice(arr).len(), 3);
    let s = local.obj_get(frozen_root, b"b").unwrap();
    let Val::Str(s) = s else {
        panic!("not a string");
    };
    assert_eq!(local.bytes(s), b"world");
    assert_eq!(local.used_bytes(), 0);

    // Frozen strings concatenate into a local result without touching base.
    let joined = local.concat_str(s, s).unwrap();
    assert_eq!(local.bytes(joined), b"worldworld");
    assert!(local.used_bytes() > 0);
    assert_eq!(local.bytes(s), b"world");

    // Frozen arrays cannot be flagged in place; append copies locally.
    assert!(!local.set_arr_flags(arr, ArrFlags::SEQUENCE));
    assert!(!local.add_arr_flags(arr, ArrFlags::SEQUENCE));
    let appended = local.append_arr_val(arr, Val::Int(99)).unwrap();
    assert_eq!(encoded(&local, appended), "[1,2,{\"s\":\"hello\"},99]");
    assert_eq!(local.arr_len(arr), 3);
    let suf = local
        .append_arr_suffix(arr, &[Val::Int(7), Val::Int(8)])
        .unwrap();
    assert_eq!(encoded(&local, suf), "[1,2,{\"s\":\"hello\"},7,8]");

    // Local arrays and objects may contain frozen values.
    let local_arr = local
        .put_arr(&[arr, Val::Int(5)], ArrFlags::SEQUENCE)
        .unwrap();
    assert_eq!(local.depth(local_arr), 3);
    assert_eq!(encoded(&local, local_arr), "[[1,2,{\"s\":\"hello\"}],5]");
    let mut b = local.new_obj();
    b.add(&mut local, b"x", arr).unwrap();
    b.add_str(&mut local, s, Val::Int(1)).unwrap();
    let local_obj = local.put_obj(&b).unwrap();
    assert_eq!(
        encoded(&local, local_obj),
        "{\"x\":[1,2,{\"s\":\"hello\"}],\"world\":1}"
    );
    assert!(equal(&local, local_arr, local_arr));
    assert_eq!(local.obj_get(local_obj, b"world"), Some(Val::Int(1)));

    // encode_pretty traverses frozen and local values alike.
    let mut pretty = Vec::new();
    jsonata_value::encode_pretty(&local, local_obj, &mut pretty);
    assert!(String::from_utf8(pretty).unwrap().contains("\"x\": ["));

    // Frozen data is still untouched after all local mutations.
    assert_eq!(
        encoded(&local, frozen_root),
        String::from_utf8(doc.to_vec()).unwrap()
    );

    // Second store sees the same immutable base concurrently.
    let mut other = Store::new(0);
    other.set_base(Some(frozen));
    assert_eq!(
        encoded(&other, frozen_root),
        String::from_utf8(doc.to_vec()).unwrap()
    );
    assert_eq!(
        other.obj_get(frozen_root, b"b"),
        local.obj_get(frozen_root, b"b")
    );
}

#[test]
fn freeze_rewrites_multiple_roots() {
    let mut origin = Store::new(0);
    let arr = decode(&mut origin, b"[1,2,3]").unwrap();
    let text = decode(&mut origin, br#""hello""#).unwrap();
    let mut roots = [arr, text];
    let frozen = Arc::new(origin.freeze(&mut roots).unwrap());
    let reader = Store::with_base(0, frozen);
    assert_eq!(encoded(&reader, roots[0]), "[1,2,3]");
    assert_eq!(encoded(&reader, roots[1]), "\"hello\"");
    assert_eq!(reader.used_bytes(), 0);
}

#[test]
fn freeze_refuses_store_with_base_and_set_base_resets_locals() {
    let mut base_store = Store::new(0);
    let base_root = decode(&mut base_store, br#"{"x":[1,2],"s":"base"}"#).unwrap();
    let mut base_roots = [base_root];
    let base = Arc::new(base_store.freeze(&mut base_roots).unwrap());
    let base_root = base_roots[0];

    let mut layered = Store::new(0);
    layered.set_base(Some(base.clone()));
    let local = decode(&mut layered, br#""temporary""#).unwrap();
    assert!(layered.used_bytes() > 0);
    assert_eq!(encoded(&layered, base_root), "{\"x\":[1,2],\"s\":\"base\"}");

    // Changing the base resets local pools, so old local handles are gone.
    layered.set_base(Some(base.clone()));
    assert_eq!(layered.used_bytes(), 0);
    let Val::Str(local_str) = local else {
        panic!("not a string");
    };
    assert!(layered.bytes(local_str).is_empty());
    assert_eq!(encoded(&layered, base_root), "{\"x\":[1,2],\"s\":\"base\"}");

    // A store with a frozen base cannot be frozen again.
    let mut roots = [base_root];
    let err = layered.freeze(&mut roots).expect_err("must refuse base");
    assert_eq!(err.code.as_str(), "U1005");
}
