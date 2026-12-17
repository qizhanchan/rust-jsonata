#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Property tests: no panics from arbitrary input and stable round trips.

use jsonata_value::{
    Store, Val, add, append_number, append_number15, compare_numbers, decode, div, encode, mul,
    neg, parse_number, rem, sub,
};
use proptest::prelude::*;

fn json_text() -> BoxedStrategy<String> {
    let scalar = prop_oneof![
        Just("null".to_string()),
        Just("true".to_string()),
        Just("false".to_string()),
        any::<i64>().prop_map(|n| n.to_string()),
        any::<u32>().prop_map(|n| format!("{n}.5")),
        any::<u32>().prop_map(|n| format!("1e{}", (n % 50) as i32 - 25)),
        any::<u16>().prop_map(|n| format!("0.{}", n)),
        "[-a-zA-Z0-9_ ]{0,8}".prop_map(|s| {
            let mut out = Vec::new();
            jsonata_value::encode_string(&mut out, s.as_bytes());
            String::from_utf8(out).unwrap()
        }),
    ];
    prop::collection::vec(scalar, 0..6)
        .prop_map(|scalars| {
            // Build a small value from the generated scalar tokens.
            let mut items = Vec::new();
            for token in scalars {
                items.push(token);
            }
            if items.is_empty() {
                "null".to_string()
            } else if items.len() % 2 == 0 {
                format!("[{}]", items.join(","))
            } else {
                let mut members = Vec::new();
                for (i, token) in items.iter().enumerate() {
                    members.push(format!("\"k{i}\":{token}"));
                }
                format!("{{{}}}", members.join(","))
            }
        })
        .boxed()
}

fn number_token() -> BoxedStrategy<Vec<u8>> {
    prop_oneof![
        any::<i64>().prop_map(|n| n.to_string().into_bytes()),
        any::<u64>().prop_map(|n| format!("{}", n as f64).into_bytes()),
        any::<f64>().prop_map(|f| {
            // Use a decimal text that is always valid JSON syntax.
            if f.is_finite() {
                let mut out = Vec::new();
                append_number(&Store::new(0), Val::Num(f), &mut out);
                out
            } else {
                b"0".to_vec()
            }
        }),
        "-?[0-9]{1,240}(\\.[0-9]{1,120})?([eE][+-]?[0-9]{1,12})?".prop_map(|s| {
            let mut s = s;
            if s.starts_with('-') && s.len() == 1 {
                s = "0".to_string();
            }
            s.into_bytes()
        }),
        "1e[0-9]{1,20}".prop_map(String::into_bytes),
    ]
    .boxed()
}

fn run_arithmetic(store: &mut Store, a: Val, b: Val) {
    let _ = compare_numbers(store, a, b);
    let results = [
        add(store, a, b),
        sub(store, a, b),
        mul(store, a, b),
        div(store, a, b),
        rem(store, a, b),
        neg(store, a),
    ];
    for v in results {
        let mut out = Vec::new();
        encode(store, v, &mut out);
        let mut num = Vec::new();
        append_number(store, v, &mut num);
        let mut num15 = Vec::new();
        append_number15(store, v, &mut num15);
        let _ = decode(store, &out);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn decode_never_panics_on_arbitrary_bytes(data in proptest::collection::vec(any::<u8>(), 0..512)) {
        let mut store = Store::new(1 << 20);
        let result = decode(&mut store, &data);
        if result.is_err() {
            // Failed decodes roll back local storage.
            prop_assert_eq!(store.used_bytes(), 0);
        }
    }

    #[test]
    fn parse_number_never_panics_on_arbitrary_bytes(data in proptest::collection::vec(any::<u8>(), 0..256)) {
        let mut store = Store::new(1 << 20);
        if let Ok(v) = parse_number(&mut store, &data) {
            let mut out = Vec::new();
            encode(&store, v, &mut out);
        }
    }

    #[test]
    fn encode_decode_is_stable(text in json_text()) {
        let mut store = Store::new(1 << 20);
        let v = decode(&mut store, text.as_bytes()).unwrap();
        let mut first = Vec::new();
        encode(&store, v, &mut first);
        store.reset();
        let v2 = decode(&mut store, &first).unwrap();
        let mut second = Vec::new();
        encode(&store, v2, &mut second);
        prop_assert_eq!(first, second);
        let mut pretty = Vec::new();
        jsonata_value::encode_pretty(&store, v2, &mut pretty);
        prop_assert!(!pretty.is_empty());
        prop_assert!(decode(&mut store, &pretty).is_ok());
    }

    #[test]
    fn encode_decode_is_stable_for_arbitrary_bytes(data in proptest::collection::vec(any::<u8>(), 0..256)) {
        let mut store = Store::new(1 << 20);
        if let Ok(v) = decode(&mut store, &data) {
            let mut first = Vec::new();
            encode(&store, v, &mut first);
            store.reset();
            let v2 = decode(&mut store, &first).unwrap();
            let mut second = Vec::new();
            encode(&store, v2, &mut second);
            prop_assert_eq!(first, second);
        }
    }

    #[test]
    fn arithmetic_never_panics(a_text in number_token(), b_text in number_token()) {
        let mut store = Store::new(1 << 22);
        let Ok(a) = parse_number(&mut store, &a_text) else {
            return Ok(());
        };
        let Ok(b) = parse_number(&mut store, &b_text) else {
            return Ok(());
        };
        run_arithmetic(&mut store, a, b);
        // Also exercise normalized doubles from raw bits.
        let _ = from_bits_arith(&mut store, a, b);
    }
}

fn from_bits_arith(store: &mut Store, a: Val, b: Val) -> Option<()> {
    // Keep a few fixed extreme values in every case as well.
    let extremes = [
        Val::Int(i64::MIN),
        Val::Int(i64::MAX),
        Val::Int(-1),
        Val::Int(0),
        Val::Num(f64::NAN),
        Val::Num(f64::INFINITY),
        Val::Num(f64::NEG_INFINITY),
        Val::Num(-0.0),
        a,
        b,
    ];
    for &x in &extremes {
        for &y in &extremes {
            let _ = compare_numbers(store, x, y);
            let _ = add(store, x, y);
            let _ = sub(store, x, y);
            let _ = mul(store, x, y);
            let _ = div(store, x, y);
            let _ = rem(store, x, y);
            let _ = neg(store, x);
        }
    }
    Some(())
}

#[test]
fn arithmetic_edge_cases_do_not_panic() {
    let s = Store::new(0);
    for (a, b) in [
        (Val::Int(i64::MIN), Val::Int(-1)),
        (Val::Int(i64::MIN), Val::Int(1)),
        (Val::Int(i64::MAX), Val::Int(-1)),
        (Val::Int(0), Val::Int(0)),
        (Val::Num(f64::NAN), Val::Int(0)),
        (Val::Num(f64::INFINITY), Val::Num(f64::NEG_INFINITY)),
    ] {
        let _ = add(&s, a, b);
        let _ = sub(&s, a, b);
        let _ = mul(&s, a, b);
        let _ = div(&s, a, b);
        let _ = rem(&s, a, b);
        let _ = neg(&s, a);
        let _ = compare_numbers(&s, a, b);
    }
    assert!(matches!(
        div(&s, Val::Int(i64::MIN), Val::Int(-1)),
        Val::Num(x) if x == 9223372036854775808.0
    ));
    assert_eq!(rem(&s, Val::Int(i64::MIN), Val::Int(-1)), Val::Int(0));
    let neg_min = neg(&s, Val::Int(i64::MIN));
    assert!(matches!(neg_min, Val::Num(_)));

    let mut store = Store::new(0);
    for text in [
        "1e999999999",
        "1e-999999999",
        "1e999999999999999999999999999999",
        "1e-999999999999999999999999999999",
    ] {
        let v = parse_number(&mut store, text.as_bytes()).unwrap();
        assert!(matches!(v, Val::Big(_)));
        let mut out = Vec::new();
        encode(&store, v, &mut out);
        assert_eq!(out, text.as_bytes());
    }
}
