#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Value construction and JSON tables.

use jsonata_value::{
    ArrFlags, ErrorCode, FuncId, MAX_LIMIT, Store, Str, Val, decode, encode, encode_pretty, equal,
};

fn encoded(store: &Store, v: Val) -> String {
    let mut out = Vec::new();
    encode(store, v, &mut out);
    String::from_utf8(out).expect("encoded output is valid UTF-8")
}

fn encoded_pretty(store: &Store, v: Val) -> String {
    let mut out = Vec::new();
    encode_pretty(store, v, &mut out);
    String::from_utf8(out).expect("encoded output is valid UTF-8")
}

fn decode_ok(store: &mut Store, input: &str) -> Val {
    decode(store, input.as_bytes()).expect("decode failed")
}

fn put_str(store: &mut Store, text: &str) -> Str {
    store.put_bytes(text.as_bytes()).expect("put_bytes")
}

fn make_big(store: &mut Store, text: &str) -> Val {
    let s = store.put_bytes(text.as_bytes()).expect("put_bytes");
    Val::Big(s)
}

#[test]
fn decode_encode_round_trip() {
    let mut s = Store::new(0);
    let input = r#" { "a": [1, -0, 1.0, 1e3, 1e21, 1e-7, 123e-20, 5e-324, 1.7976931348623157e308,
        9007199254740993, 9223372036854775808, 589084071224307838838,
        12345678901234567.89, 19.90],
        "b": {"c": null, "d": true, "e": false},
        "s": "hi\n\"\\/\u0001" } "#;
    let v = decode_ok(&mut s, input);
    let want = r#"{"a":[1,0,1,1000,1e+21,1e-7,1.23e-18,5e-324,1.7976931348623157e+308,9007199254740993,9223372036854775808,589084071224307838838,12345678901234567.89,19.9],"b":{"c":null,"d":true,"e":false},"s":"hi\n\"\\/\u0001"}"#;
    assert_eq!(encoded(&s, v), want);
}

#[test]
fn decode_rejects_invalid_json() {
    let bad = [
        "",
        " ",
        "\n\t",
        "{",
        "[",
        "]",
        "}",
        "{\"a\":1",
        "[1,2",
        "{\"a\":1,}",
        "[1,]",
        "[,1]",
        "{\"a\":1,,\"b\":2}",
        "01",
        "-01",
        "00",
        "1.",
        ".5",
        "1e",
        "1e+",
        "1e-",
        "+1",
        "1 2",
        "{\"a\":1} x",
        "{\"a\":1}{}",
        "\"abc",
        "\"a\x01b\"",
        "\"\x00\"",
        "\"\\x\"",
        "\"\\a\"",
        "\"\\u12\"",
        "\"\\uZZZZ\"",
        "\"\\u12G4\"",
        "tru",
        "fals",
        "nul",
        "truex",
        "NaN",
        "Infinity",
        "undefined",
        "{1:2}",
        "{\"a\" 1}",
        "{\"a\":}",
        "{\"a\":1 \"b\":2}",
        "'a'",
        "\"a\" \"b\"",
        "[1 2]",
    ];
    for input in bad {
        let mut s = Store::new(0);
        let err = decode(&mut s, input.as_bytes()).expect_err("should reject");
        assert_eq!(err.code, ErrorCode::Json, "input {input:?}");
        assert_eq!(err.code.as_str(), "D2001");
        assert!(err.offset.is_some(), "input {input:?}");
    }
}

#[test]
fn decode_error_offsets() {
    let cases: [(&str, usize); 7] = [
        (r#"{"a":1} x"#, 8),
        (r#"[1,]"#, 3),
        (r#"{"a":1,}"#, 7),
        (r#"01"#, 1),
        (r#"1."#, 2),
        ("\"a\x01b\"", 2),
        (r#""\x""#, 1),
    ];
    for (input, offset) in cases {
        let mut s = Store::new(0);
        let err = decode(&mut s, input.as_bytes()).expect_err("should reject");
        assert_eq!(err.offset, Some(offset), "input {input:?} err {err:?}");
    }
}

#[test]
fn decode_surrogates_and_utf8() {
    let cases: [(&str, &[u8], &str); 8] = [
        (r#""\ud83d\ude00""#, &[0xF0, 0x9F, 0x98, 0x80], "\"😀\""),
        (r#""\uD83D\uDE00""#, &[0xF0, 0x9F, 0x98, 0x80], "\"😀\""),
        (r#""\ud800""#, &[0xED, 0xA0, 0x80], r#""\ud800""#),
        (r#""\udfff""#, &[0xED, 0xBF, 0xBF], r#""\udfff""#),
        (r#""\ud83dx""#, &[0xED, 0xA0, 0xBD, b'x'], r#""\ud83dx""#),
        (
            r#""\ude42\ud83d""#,
            &[0xED, 0xB9, 0x82, 0xED, 0xA0, 0xBD],
            r#""\ude42\ud83d""#,
        ),
        (
            r#""\ud800\udc00""#,
            &[0xF0, 0x90, 0x80, 0x80],
            "\"\u{10000}\"",
        ),
        (
            r#""\ud800\u0041""#,
            &[0xED, 0xA0, 0x80, b'A'],
            r#""\ud800A""#,
        ),
    ];
    for (input, bytes, out) in cases {
        let mut s = Store::new(0);
        let v = decode_ok(&mut s, input);
        let Val::Str(r) = v else {
            panic!("{input}: not a string");
        };
        assert_eq!(s.bytes(r), bytes, "{input}");
        assert_eq!(encoded(&s, v), out, "{input}");
    }
    let mut s = Store::new(0);
    let input = [b'"', 0xFF, b'b', b'"'];
    let v = decode(&mut s, &input).expect("invalid UTF-8 should be replaced");
    let Val::Str(r) = v else {
        panic!("not a string");
    };
    let want = [0xEF, 0xBF, 0xBD, b'b'];
    assert_eq!(s.bytes(r), want);
    assert_eq!(encoded(&s, v), "\"\u{FFFD}b\"");
}

#[test]
fn objects_duplicate_keys_and_lookup() {
    let mut s = Store::new(0);
    let v = decode_ok(&mut s, r#"{"a":1,"b":2,"a":3}"#);
    assert_eq!(s.obj_len(v), 2);
    assert_eq!(encoded(&s, v), r#"{"a":3,"b":2}"#);
    let k0 = put_str(&mut s, "a");
    assert_eq!(s.bytes(s.obj_key(v, 0)), b"a");
    assert_eq!(s.bytes(s.obj_key(v, 1)), b"b");
    let got = s.obj_val(v, 0);
    assert_eq!(encoded(&s, got), "3");
    let got = s.obj_get(v, b"a").expect("a");
    assert_eq!(encoded(&s, got), "3");
    let got = s.obj_get_str(v, k0).expect("a");
    assert_eq!(encoded(&s, got), "3");
    assert!(s.obj_get(v, b"z").is_none());
    assert!(s.obj_get(v, b"a ").is_none());

    let mut b = s.new_obj();
    for i in 0..12 {
        let k = format!("k{}", (b'a' + i) as char);
        b.add(&mut s, k.as_bytes(), Val::Int(i as i64)).unwrap();
    }
    b.add(&mut s, b"ka", Val::Int(99)).unwrap();
    b.add_string(&mut s, "kb", Val::Int(98)).unwrap();
    assert_eq!(b.len(), 12);
    let ov = s.put_obj(&b).expect("put_obj");
    assert_eq!(s.obj_len(ov), 12);
    for i in 0..12i64 {
        let k = format!("k{}", (b'a' + i as u8) as char);
        let x = s.obj_get(ov, k.as_bytes()).expect("key");
        let want = if i == 0 {
            99
        } else if i == 1 {
            98
        } else {
            i
        };
        assert_eq!(x, Val::Int(want), "key {k}");
    }
    assert_eq!(s.bytes(s.obj_key(ov, 0)), b"ka");
}

#[test]
fn store_memory_limit() {
    let mut s = Store::new(4);
    s.put_bytes(b"abcd").expect("within limit");
    assert_eq!(s.used_bytes(), 4);
    let err = s.put_bytes(b"e").expect_err("over limit");
    assert_eq!(err.code, ErrorCode::Limit);
    assert_eq!(err.code.as_str(), "U1002");

    let mut s2 = Store::new(47);
    let err = s2
        .put_arr(&[Val::Int(1), Val::Int(2)], ArrFlags::SEQUENCE)
        .expect_err("array over limit");
    assert_eq!(err.code, ErrorCode::Limit);

    let mut s3 = Store::new(54);
    let mut b = s3.new_obj();
    b.add(&mut s3, b"ab", Val::Int(1)).expect("Add");
    s3.put_obj(&b).expect("object at exact limit");

    let mut s4 = Store::new(53);
    let mut b2 = s4.new_obj();
    b2.add(&mut s4, b"ab", Val::Int(1)).expect("Add");
    let err = s4.put_obj(&b2).expect_err("object over limit");
    assert_eq!(err.code, ErrorCode::Limit);

    let limit = 837;
    let mut s6 = Store::new(limit);
    let mut b6 = s6.new_obj();
    for i in 0..17u8 {
        b6.add(&mut s6, &[b'a' + i], Val::Int(i64::from(i)))
            .expect("Add");
    }
    s6.put_obj(&b6).expect("17-key object at exact limit");
    assert_eq!(s6.used_bytes(), limit);

    let mut s5 = Store::new(3);
    let err = decode(&mut s5, br#""hello""#).expect_err("over limit");
    assert_eq!(err.code, ErrorCode::Limit);

    let def = Store::new(0);
    assert_eq!(def.limit(), jsonata_value::DEFAULT_LIMIT);
    let clamped = Store::new(1 << 40);
    assert_eq!(clamped.limit(), MAX_LIMIT);
    assert_eq!(MAX_LIMIT, (1 << 31) - 1);
}

#[test]
fn decode_nesting_limit() {
    let mut s = Store::new(0);
    let ok1000 = format!("{}1{}", "[".repeat(1000), "]".repeat(1000));
    let v = decode(&mut s, ok1000.as_bytes()).expect("depth 1000");
    assert!(matches!(v, Val::Arr(_)));

    for n in [1001usize, 5000] {
        let mut s2 = Store::new(0);
        let deep = format!("{}1{}", "[".repeat(n), "]".repeat(n));
        let err = decode(&mut s2, deep.as_bytes()).expect_err("too deep");
        assert_eq!(err.code, ErrorCode::Depth, "depth {n}");
    }
    {
        let mut s2 = Store::new(0);
        let empty_deep = format!("{}{}", "[".repeat(1001), "]".repeat(1001));
        let err = decode(&mut s2, empty_deep.as_bytes()).expect_err("too deep");
        assert_eq!(err.code, ErrorCode::Depth);
    }
    {
        let mut s2 = Store::new(0);
        let ok_deep = format!("{}{}", "[".repeat(1000), "]".repeat(1000));
        let v2 = decode(&mut s2, ok_deep.as_bytes()).expect("empty depth 1000");
        assert_eq!(encoded(&s2, v2).len(), 2000);
    }
    let mut s3 = Store::new(0);
    let obj1000 = format!("{}1{}", r#"{"a":"#.repeat(1000), "}".repeat(1000));
    decode(&mut s3, obj1000.as_bytes()).expect("object depth 1000");
    let mut s4 = Store::new(0);
    let obj1001 = format!("{}1{}", r#"{"a":"#.repeat(1001), "}".repeat(1001));
    let err = decode(&mut s4, obj1001.as_bytes()).expect_err("too deep");
    assert_eq!(err.code, ErrorCode::Depth);
}

#[test]
fn value_depth_limit() {
    let mut s = Store::new(0);
    let mut v = Val::Int(1);
    for i in 0..1000u32 {
        let nv = s.put_arr(&[v], ArrFlags::EMPTY).expect("put_arr");
        assert_eq!(s.depth(nv), i + 1);
        v = nv;
    }
    assert_eq!(encoded(&s, v).len(), 2001);
    let err = s.put_arr(&[v], ArrFlags::EMPTY).expect_err("too deep");
    assert_eq!(err.code, ErrorCode::Depth);
    assert_eq!(err.code.as_str(), "U1003");

    let mut s2 = Store::new(0);
    let mut ov = Val::Int(1);
    for _ in 0..1000 {
        let mut b = s2.new_obj();
        b.add(&mut s2, b"a", ov).expect("Add");
        ov = s2.put_obj(&b).expect("put_obj");
    }
    let mut b2 = s2.new_obj();
    b2.add(&mut s2, b"a", ov).expect("Add");
    let err = s2.put_obj(&b2).expect_err("too deep");
    assert_eq!(err.code, ErrorCode::Depth);
}

#[test]
fn encode_string_escapes() {
    let mut s = Store::new(0);
    let r = put_str(&mut s, "\"\\/\u{08}\t\n\u{0C}\r");
    let v = Val::Str(r);
    assert_eq!(encoded(&s, v), r#""\"\\/\b\t\n\f\r""#);

    let mut s2 = Store::new(0);
    let r2 = s2.put_bytes(&[0x00, 0x01, 0x0B, 0x1F]).unwrap();
    assert_eq!(encoded(&s2, Val::Str(r2)), r#""\u0000\u0001\u000b\u001f""#);

    let mut s3 = Store::new(0);
    let u2028 = [0xE2, 0x80, 0xA8];
    let r3 = s3.put_bytes(&u2028).unwrap();
    assert_eq!(encoded(&s3, Val::Str(r3)), "\"\u{2028}\"");

    let mut s4 = Store::new(0);
    let emoji = [0xF0, 0x9F, 0x98, 0x80];
    let r4 = s4.put_bytes(&emoji).unwrap();
    assert_eq!(encoded(&s4, Val::Str(r4)), "\"😀\"");

    let mut s5 = Store::new(0);
    let r5 = s5.put_bytes(&[0xED, 0xA0, 0x80]).unwrap();
    assert_eq!(encoded(&s5, Val::Str(r5)), r#""\ud800""#);
}

#[test]
fn encode_undef_func_and_indent() {
    let mut s = Store::new(0);
    assert_eq!(encoded(&s, Val::Undef), "");
    assert_eq!(encoded(&s, Val::Func(FuncId::new(4))), "");
    assert_eq!(encoded_pretty(&s, Val::Undef), "");
    let arr = s
        .put_arr(
            &[Val::Int(1), Val::Undef, Val::Func(FuncId::new(2))],
            ArrFlags::EMPTY,
        )
        .unwrap();
    assert_eq!(encoded(&s, arr), "[1,null,null]");

    let mut b = s.new_obj();
    b.add(&mut s, b"a", Val::Int(1)).unwrap();
    b.add(&mut s, b"b", Val::Undef).unwrap();
    b.add(&mut s, b"c", Val::Func(FuncId::new(3))).unwrap();
    b.add(&mut s, b"d", Val::Int(2)).unwrap();
    let obj = s.put_obj(&b).unwrap();
    assert_eq!(encoded(&s, obj), r#"{"a":1,"d":2}"#);
    assert_eq!(encoded_pretty(&s, obj), "{\n  \"a\": 1,\n  \"d\": 2\n}");

    let mut empty_b = s.new_obj();
    empty_b.add(&mut s, b"x", Val::Undef).unwrap();
    let empty_obj = s.put_obj(&empty_b).unwrap();
    assert_eq!(encoded(&s, empty_obj), "{}");
    assert_eq!(encoded_pretty(&s, empty_obj), "{}");
    let empty_arr = s.put_arr(&[], ArrFlags::EMPTY).unwrap();
    assert_eq!(encoded_pretty(&s, empty_arr), "[]");

    let mut s2 = Store::new(0);
    let doc = decode_ok(
        &mut s2,
        r#"{"a":[],"b":{},"c":[1,{"d":"x","e":[true,null]}],"f":2}"#,
    );
    let want = "{\n  \"a\": [],\n  \"b\": {},\n  \"c\": [\n    1,\n    {\n      \"d\": \"x\",\n      \"e\": [\n        true,\n        null\n      ]\n    }\n  ],\n  \"f\": 2\n}";
    assert_eq!(encoded_pretty(&s2, doc), want);
}

#[test]
fn numbers_encode_as_null_inside_containers() {
    let mut s = Store::new(0);
    let a = s
        .put_arr(
            &[Val::Num(f64::NAN), Val::Num(f64::INFINITY), Val::Int(1)],
            ArrFlags::EMPTY,
        )
        .unwrap();
    assert_eq!(encoded(&s, a), "[null,null,1]");
}

#[test]
fn str_compare_and_equality() {
    let mut s = Store::new(0);
    let check = |s: &mut Store, a: &str, b: &str, want: i32| {
        let ra = put_str(s, a);
        let rb = put_str(s, b);
        assert_eq!(s.str_compare(ra, rb), want, "compare {a:?} {b:?}");
        assert_eq!(s.str_compare(rb, ra), -want);
        assert_eq!(s.str_equal(ra, rb), want == 0);
    };
    check(&mut s, "a", "b", -1);
    check(&mut s, "ab", "abc", -1);
    check(&mut s, "abc", "abc", 0);
    check(&mut s, "é", "z", 1);

    let r1 = put_str(&mut s, "same");
    let _ = put_str(&mut s, "intermediate");
    let r2 = put_str(&mut s, "same");
    assert!(s.str_equal(r1, r2));
    assert_eq!(s.str_compare(r1, r2), 0);
    assert_eq!(s.bytes(r1), s.bytes(r2));

    let u10000 = s.put_bytes(&[0xF0, 0x90, 0x80, 0x80]).unwrap();
    let ue000 = s.put_bytes(&[0xEE, 0x80, 0x80]).unwrap();
    let uffff = s.put_bytes(&[0xEF, 0xBF, 0xBF]).unwrap();
    let ud800 = s.put_bytes(&[0xED, 0xA0, 0x80]).unwrap();
    let u1f600 = s.put_bytes(&[0xF0, 0x9F, 0x98, 0x80]).unwrap();
    assert_eq!(s.str_compare(u10000, ue000), -1);
    assert_eq!(s.str_compare(u10000, uffff), -1);
    assert_eq!(s.str_compare(ud800, u10000), -1);
    assert_eq!(s.str_compare(ud800, ue000), -1);
    assert_eq!(s.str_compare(u1f600, ue000), -1);
}

#[test]
fn deep_equal() {
    let mut s = Store::new(0);
    let a = decode_ok(&mut s, r#"{"a":1,"b":[2,3],"c":{"x":"y"}}"#);
    let b = decode_ok(&mut s, r#"{"c":{"x":"y"},"b":[2,3],"a":1}"#);
    assert!(equal(&s, a, b));
    let c = decode_ok(&mut s, r#"{"a":1,"b":[3,2],"c":{"x":"y"}}"#);
    assert!(!equal(&s, a, c));
    let d = decode_ok(&mut s, r#"{"a":1,"b":[2,3]}"#);
    assert!(!equal(&s, a, d));

    assert!(equal(&s, Val::Int(1), Val::Num(1.0)));
    assert!(!equal(&s, Val::Int(1), Val::Num(1.5)));
    let b1 = make_big(&mut s, "1");
    assert!(equal(&s, Val::Int(1), b1));
    let b10 = make_big(&mut s, "1.0");
    assert!(equal(&s, Val::Int(1), b10));
    let b15 = make_big(&mut s, "1.5");
    assert!(equal(&s, Val::Num(1.5), b15));
    let b01 = make_big(&mut s, "0.1");
    assert!(!equal(&s, Val::Num(0.1), b01));
    assert!(!equal(&s, Val::Num(f64::NAN), Val::Num(f64::NAN)));

    let s1 = put_str(&mut s, "abc");
    let _ = put_str(&mut s, "padding");
    let s2 = put_str(&mut s, "abc");
    let s3 = put_str(&mut s, "abd");
    assert!(equal(&s, Val::Str(s1), Val::Str(s2)));
    assert!(!equal(&s, Val::Str(s1), Val::Str(s3)));
    assert!(!equal(&s, Val::Null, Val::Undef));
    assert!(equal(&s, Val::Undef, Val::Undef));
    assert!(equal(&s, Val::Bool(true), Val::Bool(true)));
    assert!(!equal(&s, Val::Bool(true), Val::Bool(false)));
    assert!(equal(
        &s,
        Val::Func(FuncId::new(1)),
        Val::Func(FuncId::new(1))
    ));
    assert!(!equal(
        &s,
        Val::Func(FuncId::new(1)),
        Val::Func(FuncId::new(2))
    ));
}

#[test]
fn large_object_200k() {
    let mut data = Vec::with_capacity(2_000_000);
    data.push(b'{');
    const N: usize = 200_000;
    for i in 0..N {
        if i > 0 {
            data.push(b',');
        }
        data.extend_from_slice(b"\"k");
        data.extend_from_slice(i.to_string().as_bytes());
        data.extend_from_slice(b"\":");
        data.extend_from_slice(i.to_string().as_bytes());
    }
    data.extend_from_slice(b",\"k0\":-1}");
    let mut s = Store::new(0);
    let v = decode(&mut s, &data).expect("decode 200k object");
    assert_eq!(s.obj_len(v), N);
    let entries = s.obj_entries(v);
    assert_eq!(s.bytes(entries[0].key), b"k0");
    assert_eq!(entries[0].val, Val::Int(-1));
    assert_eq!(s.bytes(entries[1].key), b"k1");
    assert_eq!(entries[1].val, Val::Int(1));
    assert_eq!(s.bytes(entries[N - 1].key), b"k199999");
    assert_eq!(entries[N - 1].val, Val::Int(199999));
    for idx in [0usize, 1, 15, 16, 17, 42, 1000, 100_000, 199_999] {
        let key = format!("k{idx}");
        let got = s.obj_get(v, key.as_bytes()).expect("key");
        let want = if idx == 0 { -1 } else { idx as i64 };
        assert_eq!(got, Val::Int(want));
        let ks = put_str(&mut s, &key);
        assert_eq!(s.obj_get_str(v, ks), Some(got));
    }
    assert!(s.obj_get(v, b"k200000").is_none());
}

#[test]
fn builder_large_index_dedup() {
    let mut s = Store::new(0);
    let mut b = s.new_obj();
    for i in 0..1000 {
        let key = format!("key{i}");
        b.add(&mut s, key.as_bytes(), Val::Int(i as i64)).unwrap();
    }
    for i in (0..1000).step_by(37) {
        let key = format!("key{i}");
        b.add(&mut s, key.as_bytes(), Val::Int((i + 10000) as i64))
            .unwrap();
    }
    assert_eq!(b.len(), 1000);
    let v = s.put_obj(&b).unwrap();
    assert_eq!(s.obj_len(v), 1000);
    for i in 0..1000i64 {
        let key = format!("key{i}");
        let want = if i % 37 == 0 { i + 10000 } else { i };
        let got = s.obj_get(v, key.as_bytes()).unwrap();
        assert_eq!(got, Val::Int(want), "key {key}");
        if i > 0 && i % 37 == 0 {
            assert_eq!(s.bytes(s.obj_key(v, i as usize)), key.as_bytes());
        }
    }
}

#[test]
fn array_store_and_flags() {
    let mut s = Store::new(0);
    let v = s
        .put_arr(
            &[Val::Int(10), Val::Int(20)],
            ArrFlags::SEQUENCE | ArrFlags::KEEP_SINGLETON,
        )
        .unwrap();
    assert_eq!(s.arr_len(v), 2);
    let id = v.as_arr().unwrap();
    assert_eq!(s.arr_len_at(id), 2);
    assert_eq!(s.arr_at(v, 0), Val::Int(10));
    assert_eq!(s.arr_at(v, 1), Val::Int(20));
    assert_eq!(s.arr_at(v, 2), Val::Undef);
    assert_eq!(
        s.arr_flags(v),
        ArrFlags::SEQUENCE | ArrFlags::KEEP_SINGLETON
    );
    assert!(s.set_arr_flags(v, ArrFlags::CONS));
    assert_eq!(s.arr_flags(v), ArrFlags::CONS);
    assert!(add_arr_flags(&mut s, v, ArrFlags::TUPLE_STREAM));
    assert_eq!(s.arr_flags(v), ArrFlags::CONS | ArrFlags::TUPLE_STREAM);
    assert_eq!(s.arr_len(Val::Int(1)), 0);
}

// Tiny wrappers so the test file can use reference-like names without making
// the crate's public API larger than needed.
fn add_arr_flags(store: &mut Store, v: Val, flags: ArrFlags) -> bool {
    store.add_arr_flags(v, flags)
}
