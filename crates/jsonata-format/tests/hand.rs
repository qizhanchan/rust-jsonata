#![forbid(unsafe_code)]
#![allow(clippy::assertions_on_constants)]
//! Hand-written tests for number, integer and date formatting.

use jsonata_format::{
    NumberOptions, format_datetime, format_integer, format_number, parse_datetime, parse_integer,
};
use jsonata_value::{Store, Val, parse_number};

fn stored(store: &mut Store, text: &str) -> Val {
    match parse_number(store, text.as_bytes()) {
        Ok(v) => v,
        Err(_) => Val::Undef,
    }
}

fn fmt_num(store: &Store, v: Val, pic: &str, opts: &NumberOptions) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    match format_number(store, v, pic.as_bytes(), opts, &mut out) {
        Ok(()) => Ok(out),
        Err(e) => Err(e.code.to_string()),
    }
}

#[test]
fn format_number_exact_integers() {
    let opts = NumberOptions::default();
    let cases = [
        ("9007199254740993", "#,##0", "9,007,199,254,740,993"),
        ("9007199254740993", "0%", "900719925474099300%"),
        ("-9223372036854775808", "0", "-9223372036854775808"),
        ("9223372036854775807", "#,##0", "9,223,372,036,854,775,807"),
        ("9223372036854775807", "0.00e0", "9.22e18"),
        ("9007199254740992.5", "#,##0.0", "9,007,199,254,740,992.5"),
        (
            "123456789012345678901234567890",
            "#,##0",
            "123,456,789,012,345,678,901,234,567,890",
        ),
        ("1e30", "0.0e0", "1.0e30"),
        ("1e-30", "0.0e0", "1.0e-30"),
        ("0", "#", "0"),
    ];
    for (input, pic, want) in cases {
        let mut store = Store::new(0);
        let v = stored(&mut store, input);
        let got = fmt_num(&store, v, pic, &opts);
        assert_eq!(
            got.as_deref(),
            Ok(want.as_bytes()),
            "formatNumber({input}, {pic:?})"
        );
    }
}

#[test]
fn format_integer_exact_integers() {
    let mut store = Store::new(0);
    let cases = [
        ("9007199254740993", "0", "9007199254740993"),
        ("9007199254740993", "#,##0", "9,007,199,254,740,993"),
        ("-9223372036854775808", "0", "-9223372036854775808"),
        ("12345678901234567890", "0", "12345678901234567890"),
        ("1e15", "I", "1000000000000000"),
        ("1e15", "0;o", "1000000000000000th"),
        ("12345678901234567890", "A", "DYIPIMQCQUIULN"),
    ];
    for (input, pic, want) in cases {
        let v = stored(&mut store, input);
        let mut out = Vec::new();
        match format_integer(&store, v, pic.as_bytes(), &mut out) {
            Ok(()) => assert_eq!(out, want.as_bytes(), "formatInteger({input}, {pic:?})"),
            Err(e) => assert!(false, "formatInteger({input}, {pic:?}): {}", e.code),
        }
    }
}

#[test]
fn parse_integer_exact() {
    let mut store = Store::new(0);
    let v = match parse_integer(&mut store, b"9007199254740993", b"0") {
        Ok(v) => v,
        Err(e) => {
            assert!(false, "parseInteger: {}", e.code);
            Val::Undef
        }
    };
    assert_eq!(v, Val::Int(9_007_199_254_740_993));
    let v = match parse_integer(&mut store, b"1,234,567,890,123,456,789,012,345", b"#,##0") {
        Ok(v) => v,
        Err(e) => {
            assert!(false, "parseInteger: {}", e.code);
            Val::Undef
        }
    };
    match v {
        Val::Big(s) => assert_eq!(store.bytes(s), b"1234567890123456789012345"),
        _ => assert!(false, "huge parseInteger should be Big"),
    }
    // Huge grouping-separator picture and input must be linear, not quadratic.
    let mut big_pic = Vec::new();
    big_pic.push(b'#');
    for _ in 0..20_000 {
        big_pic.extend_from_slice(b"0.0,");
    }
    big_pic.push(b'0');
    let big_text = vec![b'0'; 40_000];
    match parse_integer(&mut store, &big_text, &big_pic) {
        Ok(Val::Int(0)) => {}
        Ok(other) => assert!(false, "parseInteger zeros = {other:?}"),
        Err(e) => assert!(false, "parseInteger zeros: {}", e.code),
    }
}

#[test]
fn format_date_bounded_picture() {
    let mut out = Vec::new();
    match format_datetime(0, Some(b"[Y,1000000000]"), None, &mut out) {
        Err(e) => assert_eq!(e.code, "D3142"),
        Ok(()) => assert!(false, "hostile width accepted"),
    }
    let mut out = Vec::new();
    match format_datetime(0, Some(b"[Y,102]"), None, &mut out) {
        Err(_) => {}
        Ok(()) => assert!(false, "width 102 accepted"),
    }
    let mut out = Vec::new();
    match format_datetime(0, Some(b"[Y,100]"), None, &mut out) {
        Ok(()) => assert_eq!(out.len(), 100),
        Err(e) => assert!(false, "width 100 rejected: {}", e.code),
    }
    match parse_datetime(b"1", Some(b"[Y,1000000000]"), 0) {
        Err(e) => assert_eq!(e.code, "D3142"),
        other => assert!(false, "parse hostile width: {other:?}"),
    }
}

#[test]
fn parse_datetime_utc_default_and_now_defaults() {
    match parse_datetime(b"2018-03-27T14:03:00.123", None, 0) {
        Ok(Some(ms)) => assert_eq!(ms, 1_522_159_380_123),
        other => assert!(false, "parse: {other:?}"),
    }
    let time_pic = b"[H]:[m]";
    let ms = match parse_datetime(b"13:45", Some(time_pic), 1_577_934_245_678) {
        Ok(Some(ms)) => ms,
        other => {
            assert!(false, "parse time: {other:?}");
            0
        }
    };
    let mut formatted = Vec::new();
    match format_datetime(ms, None, None, &mut formatted) {
        Ok(()) => assert!(
            formatted.len() >= 19 && &formatted[10..19] == b"T13:45:00",
            "time-only parse formatted = {:?}",
            String::from_utf8_lossy(&formatted)
        ),
        Err(e) => assert!(false, "format: {}", e.code),
    }
    let bad = [
        "2018-13-01",
        "1977-14-22T03:24Z",
        "0589-00-04T00:00Z",
        "1929-17-25T13:11Z",
        "2018-01-00",
        "2018-01-32",
        "2018-02-03T24:00:01Z",
        "2018-02-03T00:00:00+24:00",
    ];
    for text in bad {
        match parse_datetime(text.as_bytes(), None, 0) {
            Err(e) => assert_eq!(e.code, "D3110", "{text}"),
            other => assert!(false, "{text}: {other:?}, want D3110"),
        }
    }
    assert!(matches!(
        parse_datetime(b"2018-02-03T24:00:00Z", None, 0),
        Ok(Some(_))
    ));
    assert!(matches!(
        parse_datetime(b"2018-02-03T00:00:00+23:59", None, 0),
        Ok(Some(_))
    ));
    match parse_datetime(b"0000-01-01T00:00:00Z", None, 0) {
        Ok(Some(ms)) => assert_eq!(ms, -62_167_219_200_000),
        other => assert!(false, "year 0000: {other:?}"),
    }
}

#[test]
fn default_number_options_zero_value() {
    let mut store = Store::new(0);
    let v = stored(&mut store, "12345.6");
    let opts = NumberOptions {
        decimal_separator: String::new(),
        ..NumberOptions::default()
    };
    let got = fmt_num(&store, v, "#,###.00", &opts);
    assert_eq!(got.as_deref(), Ok(&b"12,345.60"[..]));
}

#[test]
fn format_number_crash_regression() {
    let mut store = Store::new(0);
    let v = stored(&mut store, "1e-8");
    let opts = NumberOptions::default();
    let got = fmt_num(&store, v, "#,###,##00.0,0", &opts);
    assert_eq!(got.as_deref(), Ok(&b"00.0,,0"[..]));
}

#[test]
fn timezone_invalid_out_of_range_path() {
    let mut out = Vec::new();
    match format_datetime(0, Some(b"[D]/"), Some(b"abc"), &mut out) {
        Ok(()) => assert_eq!(out, b"NaN/"),
        Err(e) => assert!(false, "[D]/: {}", e.code),
    }
    let mut out = Vec::new();
    match format_datetime(0, Some(b"[Dw]"), Some(b"abc"), &mut out) {
        Ok(()) => assert!(out.is_empty()),
        Err(e) => assert!(false, "[Dw]: {}", e.code),
    }
    let mut out = Vec::new();
    match format_datetime(0, Some(b"[Z]"), Some(b"abc"), &mut out) {
        Ok(()) => assert_eq!(out, b"+0N:aN"),
        Err(e) => assert!(false, "[Z]: {}", e.code),
    }
    let mut out = Vec::new();
    match format_datetime(0, Some(b"[z]"), Some(b"abc"), &mut out) {
        Ok(()) => assert_eq!(out, b"GMT+0N:aN"),
        Err(e) => assert!(false, "[z]: {}", e.code),
    }
    let mut out = Vec::new();
    match format_datetime(
        i64::MAX,
        Some(b"[FNn]|[MNn,3]|[Yw]|[YI]|[Ya]"),
        None,
        &mut out,
    ) {
        Ok(()) => assert_eq!(out, b"||||"),
        Err(e) => assert!(false, "out-of-range names: {}", e.code),
    }
    let mut out = Vec::new();
    match format_datetime(0, Some(b"[fN]"), None, &mut out) {
        Err(e) => assert_eq!(e.code, "D3133"),
        Ok(()) => assert!(false, "[fN] accepted"),
    }
}

#[test]
fn parse_datetime_with_now() {
    match parse_datetime(b"13:45", Some(b"[H]:[m]"), 1_577_934_245_678) {
        Ok(Some(ms)) => assert_eq!(ms, 1_577_972_700_000),
        other => assert!(false, "time-only parse: {other:?}"),
    }
}

#[test]
fn parse_datetime_suite_regressions() {
    match parse_datetime(
        b"2020-09-09 12:00:00 +05H30",
        Some(b"[Y0001]-[M01]-[D01] [H01]:[m01]:[s01] [Z01h01]"),
        0,
    ) {
        Ok(Some(ms)) => assert_eq!(ms, 1_599_633_000_000),
        other => assert!(false, "#84: {other:?}"),
    }
    match parse_datetime(b"201801", Some(b"[Y,1--2][M01]"), 0) {
        Ok(None) => {}
        other => assert!(false, "#86: {other:?}"),
    }
    match parse_datetime(b"2018x", Some(b"[Y,--3][M01]x"), 0) {
        Ok(None) => {}
        other => assert!(false, "#87: {other:?}"),
    }
    match parse_datetime(b"0101", Some(b"[M01][Y,1--1][D01]"), 0) {
        Ok(None) => {}
        other => assert!(false, "#88: {other:?}"),
    }
    let mut huge = Vec::new();
    huge.extend_from_slice(b"[Y");
    for _ in 0..200_000 {
        huge.extend_from_slice(b"0.");
    }
    huge.push(b']');
    match parse_datetime(b"1", Some(&huge), 0) {
        Ok(Some(_)) => {}
        other => assert!(false, "#98: {other:?}"),
    }
}
