#![forbid(unsafe_code)]
#![allow(clippy::assertions_on_constants)]
//! Scale checks for large pictures, numbers and word-form inputs.

use std::time::{Duration, Instant};

use jsonata_format::{
    NumberOptions, format_datetime, format_integer, format_number, parse_datetime, parse_integer,
};
use jsonata_value::{Store, Val, parse_number};

fn timed(name: &str, f: impl FnOnce()) -> Duration {
    let start = Instant::now();
    f();
    let elapsed = start.elapsed();
    println!("scale {name}: {:?}", elapsed);
    elapsed
}

fn assert_near_linear(label: &str, small: Duration, large: Duration) {
    let allowance = small.saturating_mul(12) + Duration::from_millis(100);
    assert!(
        large <= allowance,
        "{label}: n took {:?}, 4n took {:?} (expected near-linear)",
        small,
        large
    );
}

#[test]
fn long_picture_number_linear() {
    let opts = NumberOptions::default();
    let store = Store::new(0);
    let value = Val::Int(12345);
    let make = |n: usize| {
        let mut p = vec![b'a'; n];
        p.extend_from_slice(b"#,##0.00");
        p
    };
    let run = |n: usize| {
        let pic = make(n);
        let mut out = Vec::new();
        let t = timed(&format!("format_number picture n={n}"), || {
            if format_number(&store, value, &pic, &opts, &mut out).is_err() {
                out.clear();
            }
        });
        assert_eq!(out.len(), n + 9);
        t
    };
    let small = run(100_000);
    let large = run(400_000);
    assert_near_linear("format_number long picture", small, large);
}

#[test]
fn long_picture_integer_linear() {
    let store = Store::new(0);
    let value = Val::Int(7);
    let make = |n: usize| vec![b'0'; n];
    let run = |n: usize| {
        let pic = make(n);
        let mut out = Vec::new();
        let t = timed(&format!("format_integer picture n={n}"), || {
            if format_integer(&store, value, &pic, &mut out).is_err() {
                out.clear();
            }
        });
        assert_eq!(out.len(), n);
        t
    };
    let small = run(50_000);
    let large = run(200_000);
    assert_near_linear("format_integer long picture", small, large);
}

#[test]
fn big_number_one_million_digits() {
    let mut digits = Vec::with_capacity(1_000_000);
    digits.push(b'9');
    for i in 1..1_000_000 {
        digits.push(b'0' + (i % 10) as u8);
    }
    let mut store = Store::new(0);
    let Ok(v) = parse_number(&mut store, &digits) else {
        assert!(false, "parse one-million-digit number");
        return;
    };
    assert!(matches!(v, Val::Big(_)));
    let opts = NumberOptions::default();
    let mut out = Vec::new();
    timed("format_number 1M-digit Big #,##0", || {
        match format_number(&store, v, b"#,##0", &opts, &mut out) {
            Ok(()) => {}
            Err(e) => assert!(false, "format_number Big: {}", e.code),
        }
    });
    assert_eq!(out.len(), 1_333_333);
    out.clear();
    timed("format_integer 1M-digit Big 0", || {
        match format_integer(&store, v, b"0", &mut out) {
            Ok(()) => {}
            Err(e) => assert!(false, "format_integer Big: {}", e.code),
        }
    });
    assert_eq!(out, digits);
}

#[test]
fn long_word_form_number_linear() {
    let build = |words: usize| {
        let mut text = Vec::with_capacity(words * 12);
        for _ in 0..words {
            text.extend_from_slice(b"one thousand ");
        }
        text
    };
    let run = |words: usize| {
        let text = build(words);
        let mut store = Store::new(0);
        timed(
            &format!("parse_integer words n={words}"),
            || match parse_integer(&mut store, &text, b"w") {
                Ok(v) => assert!(v.is_number(), "words parse result"),
                Err(e) => assert!(false, "parse_integer words: {}", e.code),
            },
        )
    };
    let small = run(10_000);
    let large = run(40_000);
    assert_near_linear("parse_integer long words", small, large);
    let one_mb = run(85_000);
    println!("scale parse_integer 1MB words: {one_mb:?}");
}

#[test]
fn long_picture_datetime_linear() {
    let make = |n: usize| {
        let mut p = vec![b'x'; n];
        p.extend_from_slice(b"[Y0001]");
        p
    };
    let run = |n: usize| {
        let pic = make(n);
        let mut out = Vec::new();
        let t = timed(&format!("format_datetime literal n={n}"), || {
            if format_datetime(0, Some(&pic), None, &mut out).is_err() {
                out.clear();
            }
        });
        assert_eq!(out.len(), n + 4);
        t
    };
    let small = run(100_000);
    let large = run(400_000);
    assert_near_linear("format_datetime long picture", small, large);
}

#[test]
fn adversarial_parse_picture_many_parts() {
    let run = |parts: usize| {
        let mut pic = Vec::new();
        for _ in 0..parts {
            pic.extend_from_slice(b"[Y]");
        }
        let text = b"11111111111111111111";
        timed(&format!("parse_datetime parts n={parts}"), || {
            let _ = parse_datetime(text, Some(&pic), 0);
        })
    };
    let small = run(5_000);
    let large = run(20_000);
    assert_near_linear("parse_datetime adjacent parts", small, large);
}

#[test]
fn one_megabyte_pictures() {
    let opts = NumberOptions::default();
    let store = Store::new(0);
    let value = Val::Int(42);
    let mut pic = vec![b'a'; 1_000_000];
    pic.extend_from_slice(b"0.00");
    let mut out = Vec::new();
    timed("1MB format_number picture", || {
        if format_number(&store, value, &pic, &opts, &mut out).is_err() {
            out.clear();
        }
    });
    assert_eq!(out.len(), 1_000_005);

    let pic = vec![b'0'; 1_000_000];
    out.clear();
    timed("1MB format_integer picture", || {
        if format_integer(&store, value, &pic, &mut out).is_err() {
            out.clear();
        }
    });
    assert_eq!(out.len(), 1_000_000);

    let pic = vec![b'x'; 1_000_000];
    let mut dpic = pic.clone();
    dpic.extend_from_slice(b"[Y0001]");
    out.clear();
    timed("1MB format_datetime picture", || {
        if format_datetime(0, Some(&dpic), None, &mut out).is_err() {
            out.clear();
        }
    });
    assert_eq!(out.len(), 1_000_004);

    let mut store = Store::new(0);
    timed("1MB parse_integer picture", || {
        let _ = parse_integer(&mut store, b"42", &pid_by_size());
    });

    let mut huge_dt = Vec::with_capacity(1_000_003);
    huge_dt.extend_from_slice(b"[Y");
    for _ in 0..500_000 {
        huge_dt.extend_from_slice(b"0.");
    }
    huge_dt.push(b']');
    timed("1MB parse_datetime picture", || {
        let _ = parse_datetime(b"1", Some(&huge_dt), 0);
    });

    let mut huge_text = Vec::with_capacity(1_000_000);
    for _ in 0..83_333 {
        huge_text.extend_from_slice(b"one thousand ");
    }
    timed("1MB long word-form parse_integer", || {
        let _ = parse_integer(&mut store, &huge_text, b"w");
    });
}

fn pid_by_size() -> Vec<u8> {
    let mut pic = vec![b'0'; 1_000_000];
    pic.shrink_to_fit();
    pic
}
