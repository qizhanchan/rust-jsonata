#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Tests for `mark` and `rollback`.

use jsonata_value::{Store, Val, decode, encode, equal};

fn encoded(store: &Store, v: Val) -> String {
    let mut out = Vec::new();
    encode(store, v, &mut out);
    String::from_utf8(out).expect("valid UTF-8")
}

#[test]
fn store_mark_rollback() {
    let mut s = Store::new(0);
    s.set_poison(true);
    let root = decode(&mut s, br#"{"a":[1,2],"s":"hello"}"#).unwrap();
    let before = s.mark();
    for _ in 0..50 {
        let m = s.mark();
        decode(&mut s, br#"{"tmp":[1,2,3,4,5],"x":"abcdef"}"#).unwrap();
        s.rollback(m);
    }
    assert_eq!(s.mark(), before);
    assert_eq!(encoded(&s, root), r#"{"a":[1,2],"s":"hello"}"#);
    s.rollback(before);
    assert_eq!(s.mark(), before);
}

#[test]
fn append_in_place_and_rollback() {
    let mut s = Store::new(0);
    let base = decode(&mut s, b"[1,2,3]").unwrap();
    let m = s.mark();
    let ext = s
        .append_arr_suffix(base, &[Val::Int(4), Val::Int(5)])
        .unwrap();
    let want = decode(&mut s, b"[1,2,3,4,5]").unwrap();
    assert!(equal(&s, ext, want));
    assert_eq!(encoded(&s, base), "[1,2,3]");
    s.rollback(m);
    assert_eq!(encoded(&s, base), "[1,2,3]");

    let sh = s.put_bytes(b"hello").unwrap();
    let m2 = s.mark();
    let world = s.put_bytes(b"world").unwrap();
    let joined = s.concat_str(sh, world).unwrap();
    assert_eq!(s.bytes(joined), b"helloworld");
    assert_eq!(s.bytes(sh), b"hello");
    s.rollback(m2);
    assert_eq!(s.bytes(sh), b"hello");
}
