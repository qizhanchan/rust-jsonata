#![forbid(unsafe_code)]
#![allow(clippy::assertions_on_constants)]
//! Reusable pictures: Send + Sync, buffer-capacity checks, and timing.

use std::hint::black_box;
use std::time::Instant;

use jsonata_format::{
    DateTimePicture, IntegerPicture, NumberOptions, NumberPicture, format_datetime, format_integer,
    format_number, parse_datetime, parse_integer,
};
use jsonata_value::{Store, Val};

fn assert_send_sync<T: Send + Sync>() {}

#[test]
fn pictures_are_send_sync() {
    assert_send_sync::<NumberPicture>();
    assert_send_sync::<IntegerPicture>();
    assert_send_sync::<DateTimePicture>();
}

#[test]
fn parsed_formatting_keeps_output_capacity() {
    let opts = NumberOptions::default();
    let mut store = Store::new(0);

    let np = match NumberPicture::parse(b"#,##0.00", &opts) {
        Ok(p) => p,
        Err(e) => {
            assert!(false, "parse number picture: {}", e.code);
            return;
        }
    };
    let mut out = Vec::with_capacity(128);
    let cap = out.capacity();
    let ptr = out.as_ptr();
    for v in [
        Val::Int(1234567),
        Val::Num(1234.5678),
        Val::Int(-42),
        Val::Int(0),
    ] {
        out.clear();
        match np.format(&store, v, &mut out) {
            Ok(()) => {}
            Err(e) => assert!(false, "format number: {}", e.code),
        }
        assert_eq!(
            out.capacity(),
            cap,
            "number format grew preallocated output"
        );
        assert_eq!(out.as_ptr(), ptr);
    }

    let ip = match IntegerPicture::parse(b"w") {
        Ok(p) => p,
        Err(e) => {
            assert!(false, "parse integer picture: {}", e.code);
            return;
        }
    };
    for v in [Val::Int(123456), Val::Int(-7), Val::Int(0)] {
        out.clear();
        match ip.format(&store, v, &mut out) {
            Ok(()) => {}
            Err(e) => assert!(false, "format integer: {}", e.code),
        }
        assert_eq!(
            out.capacity(),
            cap,
            "integer format grew preallocated output"
        );
        assert_eq!(out.as_ptr(), ptr);
    }

    let dp = match DateTimePicture::parse(Some(b"[Y0001]-[M01]-[D01]T[H01]:[m01]:[s01]Z")) {
        Ok(p) => p,
        Err(e) => {
            assert!(false, "parse datetime picture: {}", e.code);
            return;
        }
    };
    for ms in [0i64, 1_521_801_216_617, -1] {
        out.clear();
        match dp.format(ms, None, &mut out) {
            Ok(()) => {}
            Err(e) => assert!(false, "format datetime: {}", e.code),
        }
        assert_eq!(
            out.capacity(),
            cap,
            "datetime format grew preallocated output"
        );
        assert_eq!(out.as_ptr(), ptr);
    }

    // Also check the default ISO date picture (contains a [Z] component).
    let iso = match DateTimePicture::parse(None) {
        Ok(p) => p,
        Err(e) => {
            assert!(false, "parse ISO picture: {}", e.code);
            return;
        }
    };
    for ms in [0i64, 1_521_801_216_617, -1] {
        out.clear();
        match iso.format(ms, None, &mut out) {
            Ok(()) => {}
            Err(e) => assert!(false, "format ISO datetime: {}", e.code),
        }
        assert_eq!(out.capacity(), cap, "ISO datetime format grew output");
        assert_eq!(out.as_ptr(), ptr);
    }

    let _ = &mut store;
}

fn iterations() -> usize {
    if cfg!(debug_assertions) {
        2_000
    } else {
        200_000
    }
}

#[test]
fn picture_reuse_timings() {
    let iters = iterations();
    let opts = NumberOptions::default();
    let mut store = Store::new(0);

    // Number: "#,##0.00"
    let np = match NumberPicture::parse(b"#,##0.00", &opts) {
        Ok(p) => p,
        Err(_) => return,
    };
    let mut out = Vec::with_capacity(64);
    let value = Val::Num(1234567.891);
    for _ in 0..100 {
        out.clear();
        let _ = np.format(&store, value, &mut out);
    }
    let start = Instant::now();
    for i in 0..iters {
        out.clear();
        let pic = black_box(if i & 1 == 0 {
            b"#,##0.00".as_slice()
        } else {
            b"#,##0.0".as_slice()
        });
        let _ = format_number(&store, black_box(value), pic, &opts, &mut out);
        black_box(out.as_slice());
    }
    let one_shot = start.elapsed();
    let start = Instant::now();
    for _ in 0..iters {
        out.clear();
        let _ = np.format(&store, black_box(value), &mut out);
        black_box(out.as_slice());
    }
    let reused = start.elapsed();
    println!(
        "timing formatNumber #,##0.00: one-shot {:?}/call, reused {:?}/call",
        one_shot / iters as u32,
        reused / iters as u32
    );

    // Integer: "w"
    let ip = match IntegerPicture::parse(b"w") {
        Ok(p) => p,
        Err(_) => return,
    };
    let ival = Val::Int(1234567);
    for _ in 0..100 {
        out.clear();
        let _ = ip.format(&store, ival, &mut out);
    }
    let start = Instant::now();
    for i in 0..iters {
        out.clear();
        let pic = black_box(if i & 1 == 0 {
            b"w".as_slice()
        } else {
            b"Ww".as_slice()
        });
        let _ = format_integer(&store, black_box(ival), pic, &mut out);
        black_box(out.as_slice());
    }
    let one_shot = start.elapsed();
    let start = Instant::now();
    for _ in 0..iters {
        out.clear();
        let _ = ip.format(&store, black_box(ival), &mut out);
        black_box(out.as_slice());
    }
    let reused = start.elapsed();
    println!(
        "timing formatInteger w: one-shot {:?}/call, reused {:?}/call",
        one_shot / iters as u32,
        reused / iters as u32
    );

    // Date: full picture
    let pic: &[u8] = b"[Y0001]-[M01]-[D01]T[H01]:[m01]:[s01]Z";
    let dp = match DateTimePicture::parse(Some(pic)) {
        Ok(p) => p,
        Err(_) => return,
    };
    let ms = 1_521_801_216_617i64;
    for _ in 0..100 {
        out.clear();
        let _ = dp.format(ms, None, &mut out);
    }
    let start = Instant::now();
    for i in 0..iters {
        out.clear();
        let p = black_box(if i & 1 == 0 {
            b"[Y0001]-[M01]-[D01]T[H01]:[m01]:[s01]Z".as_slice()
        } else {
            b"[Y0001]-[M01]-[D01]T[H01]:[m01]:[s01]".as_slice()
        });
        let _ = format_datetime(black_box(ms), Some(p), None, &mut out);
        black_box(out.as_slice());
    }
    let one_shot = start.elapsed();
    let start = Instant::now();
    for _ in 0..iters {
        out.clear();
        let _ = dp.format(black_box(ms), None, &mut out);
        black_box(out.as_slice());
    }
    let reused = start.elapsed();
    println!(
        "timing formatDateTime full: one-shot {:?}/call, reused {:?}/call",
        one_shot / iters as u32,
        reused / iters as u32
    );

    // Parsing reuse for integer and datetime pictures.
    let word_text = b"one hundred twenty-three";
    let start = Instant::now();
    for i in 0..iters {
        store.reset();
        let p = black_box(if i & 1 == 0 {
            b"w".as_slice()
        } else {
            b"W".as_slice()
        });
        let _ = black_box(parse_integer(
            &mut store,
            black_box(word_text.as_slice()),
            p,
        ));
    }
    let one_shot = start.elapsed();
    let start = Instant::now();
    for _ in 0..iters {
        store.reset();
        let _ = black_box(ip.parse_text(&mut store, black_box(word_text.as_slice())));
    }
    let reused = start.elapsed();
    println!(
        "timing parseInteger w: one-shot {:?}/call, reused {:?}/call",
        one_shot / iters as u32,
        reused / iters as u32
    );

    let date_text: &[u8] = b"2018-03-23T10:33:36Z";
    let start = Instant::now();
    for i in 0..iters {
        let p = black_box(if i & 1 == 0 {
            b"[Y0001]-[M01]-[D01]T[H01]:[m01]:[s01]Z".as_slice()
        } else {
            b"[Y0001]-[M01]-[D01]T[H01]:[m01]:[s01]".as_slice()
        });
        let _ = black_box(parse_datetime(black_box(date_text), Some(p), 0));
    }
    let one_shot = start.elapsed();
    let start = Instant::now();
    for _ in 0..iters {
        let _ = black_box(dp.parse_text(black_box(date_text), 0));
    }
    let reused = start.elapsed();
    println!(
        "timing parseDateTime full: one-shot {:?}/call, reused {:?}/call",
        one_shot / iters as u32,
        reused / iters as u32
    );
}
