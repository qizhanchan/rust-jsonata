#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Number decoding, encoding and comparison tables.

use jsonata_value::{
    ErrorCode, Store, Val, add, append_number, append_number15, compare_numbers, div, encode,
    from_f64, mul, neg, parse_number, rem, sub, to_f64,
};

fn encoded(store: &Store, v: Val) -> String {
    let mut out = Vec::new();
    encode(store, v, &mut out);
    String::from_utf8(out).expect("valid UTF-8")
}

fn parsed(store: &mut Store, text: &str) -> Val {
    parse_number(store, text.as_bytes()).expect("parse_number")
}

fn make_big(store: &mut Store, text: &str) -> Val {
    let s = store.put_bytes(text.as_bytes()).unwrap();
    Val::Big(s)
}

#[test]
fn parse_and_encode_number_forms() {
    let cases: [(&str, &str, &str); 47] = [
        ("0", "int", "0"),
        ("-0", "int", "0"),
        ("1.0", "int", "1"),
        ("1e3", "int", "1000"),
        ("1e21", "num", "1e+21"),
        ("1e-7", "num", "1e-7"),
        ("123e-20", "num", "1.23e-18"),
        ("5e-324", "num", "5e-324"),
        ("1.7976931348623157e308", "num", "1.7976931348623157e+308"),
        ("0.1", "num", "0.1"),
        ("0.30000000000000004", "num", "0.30000000000000004"),
        ("0.30000000000000000", "num", "0.3"),
        ("100000000000000000000", "big", "100000000000000000000"),
        ("9007199254740993", "int", "9007199254740993"),
        ("9007199254740993.0", "int", "9007199254740993"),
        ("9223372036854775808.0", "big", "9223372036854775808.0"),
        ("1e19", "num", "10000000000000000000"),
        ("1e18", "int", "1000000000000000000"),
        ("1E18", "int", "1000000000000000000"),
        ("1000000000000000000.0", "int", "1000000000000000000"),
        ("-9223372036854775808.0", "int", "-9223372036854775808"),
        ("100000000000000000000e-2", "int", "1000000000000000000"),
        ("9223372036854775807", "int", "9223372036854775807"),
        ("-9223372036854775808", "int", "-9223372036854775808"),
        ("9223372036854775808", "big", "9223372036854775808"),
        ("-9223372036854775809", "big", "-9223372036854775809"),
        ("589084071224307838838", "big", "589084071224307838838"),
        ("12345678901234567.89", "big", "12345678901234567.89"),
        ("19.90", "num", "19.9"),
        ("1e-6", "num", "0.000001"),
        ("1e20", "num", "100000000000000000000"),
        ("1.5e-7", "num", "1.5e-7"),
        ("1.2345678901234567", "num", "1.2345678901234567"),
        ("1.23456789012345678", "big", "1.23456789012345678"),
        ("1e400", "big", "1e400"),
        ("-1e400", "big", "-1e400"),
        ("1e-400", "big", "1e-400"),
        ("1e999999999", "big", "1e999999999"),
        ("1e-999999999", "big", "1e-999999999"),
        (
            "1234567890123456e999999999",
            "big",
            "1234567890123456e999999999",
        ),
        ("9007199254740992.5", "big", "9007199254740992.5"),
        ("253084889808313.9995", "big", "253084889808313.9995"),
        ("4.9e-324", "big", "4.9e-324"),
        ("0.99999999999999999999", "big", "0.99999999999999999999"),
        ("-0.0", "int", "0"),
        ("1e-323", "num", "1e-323"),
        ("2.2250738585072014e-308", "num", "2.2250738585072014e-308"),
    ];
    for (text, kind, want) in cases {
        let mut s = Store::new(0);
        let v = parsed(&mut s, text);
        let got_kind = match v {
            Val::Int(_) => "int",
            Val::Num(_) => "num",
            Val::Big(_) => "big",
            _ => "other",
        };
        assert_eq!(got_kind, kind, "{text}");
        assert_eq!(encoded(&s, v), want, "{text}");
    }
}

#[test]
fn parse_number_rejects_bad_syntax() {
    let bad = [
        "", " ", "01", "-01", "00", "1.", ".5", "+1", "1e", "1e+", "1e-", "--1", "1x", "0x10",
        "NaN", "Infinity", " 1", "1 ", "1,", "1.2.3", "-", "e1", "1_e2",
    ];
    for text in bad {
        let mut s = Store::new(0);
        let err = parse_number(&mut s, text.as_bytes()).expect_err("should fail");
        assert_eq!(err.code, ErrorCode::Json, "{text:?}");
    }
}

#[test]
fn parse_number_memory_limit() {
    let mut s = Store::new(21);
    let v = parsed(&mut s, "123456789012345678901");
    assert!(matches!(v, Val::Big(_)));
    let mut s2 = Store::new(4);
    let err = parse_number(&mut s2, b"123456789012345678901").expect_err("over limit");
    assert_eq!(err.code, ErrorCode::Limit);
}

#[test]
fn from_float_and_to_float() {
    let checks: [(f64, &str, &str); 10] = [
        (0.0, "int", "0"),
        (-0.0, "int", "0"),
        (1.0, "int", "1"),
        (-42.0, "int", "-42"),
        (9007199254740992.0, "int", "9007199254740992"),
        (9007199254740994.0, "num", "9007199254740994"),
        (1e20, "num", "100000000000000000000"),
        (0.5, "num", "0.5"),
        (f64::NAN, "num", "null"),
        (f64::INFINITY, "num", "null"),
    ];
    for (f, kind, want) in checks {
        let s = Store::new(0);
        let v = from_f64(f);
        let got_kind = match v {
            Val::Int(_) => "int",
            Val::Num(_) => "num",
            _ => "other",
        };
        assert_eq!(got_kind, kind, "{f}");
        assert_eq!(encoded(&s, v), want, "{f}");
    }
    let neg_inf = from_f64(f64::NEG_INFINITY);
    assert_eq!(encoded(&Store::new(0), neg_inf), "null");

    let mut s = Store::new(0);
    let big = parsed(&mut s, "9223372036854775808");
    assert_eq!(to_f64(&s, big), 9223372036854775808.0);
    assert_eq!(to_f64(&s, Val::Int(-3)), -3.0);
    assert_eq!(to_f64(&s, Val::Num(1.25)), 1.25);
}

#[test]
fn append_number_js() {
    let cases: [(Val, &str); 17] = [
        (Val::Num(0.0), "0"),
        (Val::Num(-0.0), "0"),
        (Val::Num(1.0), "1"),
        (Val::Num(-1.25), "-1.25"),
        (Val::Num(1e21), "1e+21"),
        (Val::Num(1e20), "100000000000000000000"),
        (Val::Num(1e-6), "0.000001"),
        (Val::Num(1e-7), "1e-7"),
        (Val::Num(1.5e-7), "1.5e-7"),
        (Val::Num(123e-20), "1.23e-18"),
        (Val::Num(5e-324), "5e-324"),
        (Val::Num(1.7976931348623157e308), "1.7976931348623157e+308"),
        (Val::Num(0.1 + 0.2), "0.30000000000000004"),
        (Val::Num(f64::NAN), "null"),
        (Val::Num(f64::INFINITY), "null"),
        (Val::Num(f64::NEG_INFINITY), "null"),
        (Val::Int(i64::MIN), "-9223372036854775808"),
    ];
    for (v, want) in cases {
        let s = Store::new(0);
        let mut out = Vec::new();
        append_number(&s, v, &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), want, "{v:?}");
    }
}

#[test]
fn append_number_15() {
    let cases: [(Val, &str); 16] = [
        (Val::Num(0.1 + 0.2), "0.3"),
        (Val::Num(1.0 / 3.0), "0.333333333333333"),
        (Val::Num(1.2345678901234567), "1.23456789012346"),
        (Val::Num(1.2345678901234567e-10), "1.23456789012346e-10"),
        (Val::Num(0.0000012345678901234567), "0.00000123456789012346"),
        (Val::Num(123456789012345.67), "123456789012346"),
        (Val::Num(1.0 / (1u64 << 22) as f64), "2.38418579101563e-7"),
        (Val::Num(5e-324), "5e-324"),
        (Val::Num(1e20), "100000000000000000000"),
        (Val::Num(9007199254740994.0), "9007199254740994"),
        (Val::Num(-0.0), "0"),
        (Val::Num(f64::NAN), "null"),
        (Val::Num(f64::INFINITY), "null"),
        (Val::Num(1.7976931348623157e308), "1.7976931348623157e+308"),
        (Val::Int(i64::MAX), "9223372036854775807"),
        (Val::Num(0.1), "0.1"),
    ];
    for (v, want) in cases {
        let s = Store::new(0);
        let mut out = Vec::new();
        append_number15(&s, v, &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), want, "{v:?}");
    }
    let mut s = Store::new(0);
    let big = parsed(&mut s, "12345678901234567.89");
    let mut out = Vec::new();
    append_number15(&s, big, &mut out);
    assert_eq!(String::from_utf8(out).unwrap(), "12345678901234567.89");
}

#[test]
fn number_arithmetic() {
    type Case = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    );
    let cases: [Case; 29] = [
        ("+", "9007199254740993", "1", "int", "9007199254740994"),
        (
            "+",
            "9223372036854775807",
            "1",
            "num",
            "9223372036854776000",
        ),
        (
            "+",
            "-9223372036854775808",
            "-1",
            "num",
            "-9223372036854776000",
        ),
        (
            "+",
            "9223372036854775807",
            "-1",
            "int",
            "9223372036854775806",
        ),
        ("+", "0.1", "0.2", "num", "0.30000000000000004"),
        (
            "+",
            "589084071224307838838",
            "1",
            "num",
            "589084071224307800000",
        ),
        (
            "-",
            "9223372036854775807",
            "-1",
            "num",
            "9223372036854776000",
        ),
        (
            "-",
            "-9223372036854775808",
            "1",
            "num",
            "-9223372036854776000",
        ),
        (
            "-",
            "-9223372036854775808",
            "-1",
            "int",
            "-9223372036854775807",
        ),
        ("*", "9007199254740993", "3", "int", "27021597764222979"),
        ("*", "123456789", "987654321", "int", "121932631112635269"),
        (
            "*",
            "9223372036854775807",
            "2",
            "num",
            "18446744073709552000",
        ),
        (
            "*",
            "-9223372036854775808",
            "-1",
            "num",
            "9223372036854776000",
        ),
        (
            "*",
            "-9223372036854775808",
            "1",
            "int",
            "-9223372036854775808",
        ),
        ("/", "5", "2", "num", "2.5"),
        ("/", "6", "3", "int", "2"),
        ("/", "-6", "3", "int", "-2"),
        ("/", "27021597764222979", "3", "int", "9007199254740993"),
        ("/", "1", "0", "num", "null"),
        ("/", "-1", "0", "num", "null"),
        ("/", "0", "0", "num", "null"),
        (
            "/",
            "-9223372036854775808",
            "-1",
            "num",
            "9223372036854776000",
        ),
        ("%", "9007199254740993", "10", "int", "3"),
        ("%", "-7", "3", "int", "-1"),
        ("%", "7", "3", "int", "1"),
        ("%", "7", "-3", "int", "1"),
        ("%", "-7", "-3", "int", "-1"),
        ("%", "-9223372036854775808", "-1", "int", "0"),
        ("%", "5", "0", "num", "null"),
    ];
    for (op, a_text, b_text, kind, want) in cases {
        let mut s = Store::new(0);
        let a = parsed(&mut s, a_text);
        let b = parsed(&mut s, b_text);
        let v = match op {
            "+" => add(&s, a, b),
            "-" => sub(&s, a, b),
            "*" => mul(&s, a, b),
            "/" => div(&s, a, b),
            "%" => rem(&s, a, b),
            _ => unreachable!(),
        };
        let got_kind = match v {
            Val::Int(_) => "int",
            Val::Num(_) => "num",
            _ => "other",
        };
        assert_eq!(got_kind, kind, "{a_text} {op} {b_text}");
        assert_eq!(encoded(&s, v), want, "{a_text} {op} {b_text}");
    }
    // Remaining cases from the reference list.
    let mut s = Store::new(0);
    let a = parsed(&mut s, "-5");
    let b = parsed(&mut s, "0");
    assert_eq!(encoded(&s, rem(&s, a, b)), "null");
    let mut s = Store::new(0);
    let a = parsed(&mut s, "7.5");
    let b = parsed(&mut s, "2");
    assert_eq!(encoded(&s, rem(&s, a, b)), "1.5");

    let neg_cases: [(&str, &str, &str); 5] = [
        ("9007199254740993", "int", "-9007199254740993"),
        ("9223372036854775808", "num", "-9223372036854776000"),
        ("0", "int", "0"),
        ("0.5", "num", "-0.5"),
        ("589084071224307838838", "num", "-589084071224307800000"),
    ];
    for (text, kind, want) in neg_cases {
        let mut s = Store::new(0);
        let a = parsed(&mut s, text);
        let v = neg(&s, a);
        let got_kind = match v {
            Val::Int(_) => "int",
            Val::Num(_) => "num",
            _ => "other",
        };
        assert_eq!(got_kind, kind, "{text}");
        assert_eq!(encoded(&s, v), want, "{text}");
    }
    let s = Store::new(0);
    let v = neg(&s, Val::Int(i64::MIN));
    assert!(matches!(v, Val::Num(_)));
    assert_eq!(encoded(&s, v), "9223372036854776000");
}

fn check_cmp(s: &Store, a: Val, b: Val, want: i32) {
    assert_eq!(compare_numbers(s, a, b), want, "{a:?} vs {b:?}");
    assert_eq!(compare_numbers(s, b, a), -want, "{a:?} vs {b:?} reverse");
}

#[test]
fn compare_numbers_mixed() {
    let mut s = Store::new(0);
    let imax = parsed(&mut s, "9223372036854775807");
    let imax9 = parsed(&mut s, "9007199254740993");
    let imax2 = parsed(&mut s, "9007199254740992");
    let bneg = parsed(&mut s, "-9223372036854775809");
    let big1 = parsed(&mut s, "589084071224307838838");
    let big2 = parsed(&mut s, "589084071224307838839");
    let big63 = parsed(&mut s, "9223372036854775808");
    let big63p1 = parsed(&mut s, "9223372036854775809");
    let bigdec = parsed(&mut s, "12345678901234567.89");
    let bigpoint1 = make_big(&mut s, "0.1");
    let bighalf = make_big(&mut s, "0.5");
    let bignegpoint1 = make_big(&mut s, "-0.1");
    let big309 = make_big(&mut s, "1e309");
    let bigzero = make_big(&mut s, "0");

    check_cmp(&s, imax2, Val::Num(9007199254740992.0), 0);
    check_cmp(&s, imax9, Val::Num(9007199254740992.0), 1);
    check_cmp(&s, imax, Val::Num(9223372036854775808.0), -1);
    check_cmp(&s, big63, Val::Num(9223372036854775808.0), 0);
    check_cmp(&s, big63p1, Val::Num(9223372036854775808.0), 1);
    check_cmp(&s, imax, big63, -1);
    check_cmp(&s, big1, big2, -1);
    check_cmp(&s, big1, imax, 1);
    let imin = parsed(&mut s, "-9223372036854775808");
    check_cmp(&s, bneg, imin, -1);
    check_cmp(&s, bigdec, Val::Num(12345678901234568.0), -1);
    check_cmp(&s, bighalf, Val::Num(0.5), 0);
    check_cmp(&s, bigpoint1, Val::Num(0.1), -1);
    check_cmp(&s, bignegpoint1, Val::Num(-0.1), 1);
    check_cmp(&s, bigzero, Val::Num(-0.0), 0);
    check_cmp(&s, big309, Val::Num(1e308), 1);
    check_cmp(&s, big309, Val::Num(f64::INFINITY), -1);
    check_cmp(&s, Val::Int(-5), Val::Num(-4.5), -1);
    check_cmp(&s, Val::Int(-4), Val::Num(-4.5), 1);
    check_cmp(&s, Val::Int(5), Val::Num(5.5), -1);
    check_cmp(&s, Val::Int(5), Val::Num(4.5), 1);
    check_cmp(&s, Val::Int(-5), Val::Num(-5.0), 0);
    check_cmp(&s, Val::Int(1), Val::Num(f64::NAN), -1);
    check_cmp(&s, Val::Num(f64::NAN), big1, 1);

    let huge1 = parsed(&mut s, "1e999999999");
    assert!(matches!(huge1, Val::Big(_)));
    let huge2 = parsed(&mut s, "2e999999999");
    let huge3 = parsed(&mut s, "1e999999998");
    let huge_neg = parsed(&mut s, "-1e999999999");
    check_cmp(&s, huge1, huge2, -1);
    check_cmp(&s, huge1, huge3, 1);
    check_cmp(&s, huge1, huge1, 0);
    check_cmp(&s, huge1, Val::Num(f64::INFINITY), -1);
    check_cmp(&s, huge1, Val::Num(1e308), 1);
    check_cmp(&s, huge1, imax, 1);
    check_cmp(&s, huge_neg, huge1, -1);

    let tiny1 = parsed(&mut s, "1e-999999999");
    let tiny2 = parsed(&mut s, "2e-999999999");
    let tiny_neg = parsed(&mut s, "-1e-999999999");
    check_cmp(&s, tiny1, tiny2, -1);
    check_cmp(&s, tiny1, Val::Int(0), 1);
    check_cmp(&s, tiny1, Val::Num(5e-324), -1);
    check_cmp(&s, tiny_neg, Val::Int(0), -1);
}
