//! Hand-written tests for `moment` and `htmlentity`.

use jsonata_ext::{htmlentity, moment::Moment};

const NOW_MS: i64 = 1_800_000_000_123;

fn format_with(m: Moment, pic: &[u8]) -> String {
    let mut out = Vec::new();
    m.format(Some(pic), &mut out);
    String::from_utf8(out).unwrap_or_default()
}

fn format_default(m: Moment) -> String {
    let mut out = Vec::new();
    m.format_default(&mut out);
    String::from_utf8(out).unwrap_or_default()
}

fn iso(m: Moment) -> Option<String> {
    m.to_iso_string()
}

fn expect_iso(name: &str, m: Moment, want: &str) {
    assert_eq!(iso(m).as_deref(), Some(want), "{name}");
}

fn expect_format(name: &str, m: Moment, pic: &str, want: &str) {
    assert_eq!(format_with(m, pic.as_bytes()), want, "{name}");
}

#[test]
fn hand_parsing_and_formatting() {
    let cases = [
        ("Jan 2, 2024 10:11 AM", "2024-01-02T10:11:00.000Z"),
        ("01/02/2024 10:11:12", "2024-01-02T10:11:12.000Z"),
        ("2 January 2024", "2024-01-02T00:00:00.000Z"),
        ("2024/01/02 10:11:12", "2024-01-02T10:11:12.000Z"),
        ("2024-01-02 10:11:12 +0000 UTC", "2024-01-02T10:11:12.000Z"),
        (
            "Tue Jan 02 2024 10:11:12 GMT+0000 (Coordinated Universal Time)",
            "2024-01-02T10:11:12.000Z",
        ),
        ("2024-1-2", "2024-01-02T00:00:00.000Z"),
        ("2024-01-02  10:11", "2024-01-02T10:11:00.000Z"),
        ("2024-01-02 24:00:00", "2024-01-03T00:00:00.000Z"),
        ("2024-01-02T10:11:12+25:00", "2024-01-01T09:11:12.000Z"),
        ("2024-01-02 10:11:12,123", "2024-01-02T10:11:12.123Z"),
        ("/Date(1234567890000)/", "2009-02-13T23:31:30.000Z"),
        ("date(0)", "1970-01-01T00:00:00.000Z"),
    ];
    for (input, want) in cases {
        let m = Moment::parse(input.as_bytes(), NOW_MS);
        assert!(m.is_valid(), "Parse({input:?}) should be valid");
        expect_iso(input, m, want);
    }

    let invalid_inputs = [
        "",
        "null",
        "Z",
        "T10:00",
        "24-01-02",
        "0000-00-00",
        "0000-00-00 00:00:00",
        "2024-02-30",
        "2024-13-01",
        "2024-01-02T25:00:00Z",
        "2024-01-02 24:00:01",
        "not a date",
        "abc",
        "1381083269000",
        "2024-01-02T",
        "31 Feb 2047 02:41:22 +0100",
        "Mon, 23 May 0281 07:15:53 -0800",
    ];
    for input in invalid_inputs {
        let m = Moment::parse(input.as_bytes(), NOW_MS);
        assert!(!m.is_valid(), "Parse({input:?}) should be invalid");
    }

    let legacy = [
        ("2024", Some("2024-01-01T00:00:00.000Z")),
        ("1", Some("2001-01-01T00:00:00.000Z")),
        ("2", Some("2001-02-01T00:00:00.000Z")),
        ("32", Some("2032-01-01T00:00:00.000Z")),
        ("99", Some("1999-01-01T00:00:00.000Z")),
        ("13", None),
        ("12345", Some("+012345-01-01T00:00:00.000Z")),
        ("1/2/3", Some("2003-01-02T00:00:00.000Z")),
        ("1/2/50", Some("1950-01-02T00:00:00.000Z")),
        ("Jan 2", Some("2001-01-02T00:00:00.000Z")),
        ("2024-01-02 10:00 +080", Some("2024-01-02T08:40:00.000Z")),
        (
            "2024-01-02 10:00 +0800 UTC",
            Some("2024-01-02T10:00:00.000Z"),
        ),
        (
            "2024-01-02 10:00 +0800 EST",
            Some("2024-01-02T15:00:00.000Z"),
        ),
        ("2024-01-02 12:00 AM", Some("2024-01-02T00:00:00.000Z")),
        ("2024-01-02 0:00 PM", Some("2024-01-02T12:00:00.000Z")),
        ("(comment) 2024-01-02", Some("2024-01-02T00:00:00.000Z")),
        ("2024-01-02 (unclosed", Some("2024-01-02T00:00:00.000Z")),
    ];
    for (input, want) in legacy {
        let m = Moment::parse(input.as_bytes(), NOW_MS);
        match want {
            None => assert!(!m.is_valid(), "Parse({input:?}) should be invalid"),
            Some(want_iso) => {
                assert!(m.is_valid(), "Parse({input:?}) should be valid");
                expect_iso(input, m, want_iso);
            }
        }
    }

    let m = Moment::from_millis(946_684_800_000i64);
    assert!(m.is_valid());
    expect_format(
        "tokens",
        m,
        "YYYY-MM-DD HH:mm:ss dddd MMMM do Qo DDDD A a Z ZZ X x [T] \\YYYYY",
        "2000-01-01 00:00:00 Saturday January 6th 1st 001 AM am +00:00 +0000 946684800 946684800000 T YYYYY",
    );
    expect_format("empty picture", m, "", "");
    expect_format(
        "line terminators",
        m,
        "YYYY\nMM\rDD\u{2028}HH",
        "2000010100",
    );
    expect_format("week bar token", m, "w|", "w|");
    let nl = Moment::parse_format(b"2024\n01", b"YYYY\nMM", NOW_MS);
    expect_iso("newline in picture", nl, "2024-01-01T00:00:00.000Z");
    assert_eq!(format_default(m), "2000-01-01T00:00:00+00:00");
    expect_format("invalid", Moment::invalid(), "YYYY", "Invalid date");
    assert_eq!(iso(Moment::invalid()), None);
}

#[test]
fn hand_offset_and_bounds() {
    let base = Moment::from_millis(1_704_153_600_000i64);
    assert!(base.is_valid());
    let u = base.utc();
    expect_format("utc", u, "YYYY-MM-DDTHH:mm:ss[Z]", "2024-01-02T00:00:00Z");
    assert_eq!(format_default(u), "2024-01-02T00:00:00Z");
    expect_format(
        "local",
        u.local(),
        "YYYY-MM-DDTHH:mm:ssZ",
        "2024-01-02T00:00:00+00:00",
    );
    let a = base.with_utc_offset_number(9.0, false);
    expect_format(
        "off9",
        a,
        "YYYY-MM-DDTHH:mm:ssZ",
        "2024-01-02T09:00:00+09:00",
    );
    expect_iso("off9 instant", a, "2024-01-02T00:00:00.000Z");
    let b = base.with_utc_offset_number(9.0, true);
    expect_format(
        "off9 keep",
        b,
        "YYYY-MM-DDTHH:mm:ssZ",
        "2024-01-02T00:00:00+09:00",
    );
    expect_iso("off9 keep instant", b, "2024-01-01T15:00:00.000Z");
    let c = base.with_utc_offset_text(b"+05:30", false);
    expect_format(
        "off text",
        c,
        "YYYY-MM-DDTHH:mm:ssZ",
        "2024-01-02T05:30:00+05:30",
    );
    expect_iso("off text instant", c, "2024-01-02T00:00:00.000Z");
    let d = base.with_utc_offset_text(b"UTC+0900", false);
    expect_format("off last", d, "Z", "+09:00");
    let e = base.with_utc_offset_text(b"abc", false);
    expect_format("off bad", e, "Z", "+00:00");
    let f = base.with_utc_offset_number(16.0, false);
    expect_format("off 16 min", f, "Z", "+00:16");
    let g = base.with_utc_offset_number(-0.5, false);
    expect_format("off -0.5", g, "Z", "-00:30");
    expect_iso("utc converts offset", a.utc(), "2024-01-02T00:00:00.000Z");
    expect_format(
        "utc converts offset fmt",
        a.utc(),
        "YYYY-MM-DDTHH:mm:ss[Z]",
        "2024-01-02T00:00:00Z",
    );
    expect_format(
        "local converts offset",
        a.local(),
        "YYYY-MM-DDTHH:mm:ssZ",
        "2024-01-02T00:00:00+00:00",
    );

    assert!(!Moment::from_millis(f64::NAN).is_valid());
    assert!(!Moment::from_millis(8_640_000_000_000_000.0 + 1.0).is_valid());
    assert!(!Moment::from_millis(-8_640_000_000_000_000.0 - 1.0).is_valid());
    let mx = Moment::from_millis(8_640_000_000_000_000.0);
    assert!(mx.is_valid());
    expect_iso("max date", mx, "+275760-09-13T00:00:00.000Z");
    let mn = Moment::from_millis(-8_640_000_000_000_000.0);
    assert!(mn.is_valid());
    expect_iso("min date", mn, "-271821-04-20T00:00:00.000Z");
    assert_eq!(Moment::from_millis(1).value_of(), 1);
    assert_eq!(Moment::from_millis(1.5).value_of(), 1);
    assert_eq!(Moment::from_millis(1.9).value_of(), 1);
    assert_eq!(Moment::from_millis(-1.9).value_of(), -1);

    let bad = base.with_utc_offset_number(1e30, false);
    assert!(!bad.is_valid());
    assert!(!base.with_utc_offset_number(f64::INFINITY, false).is_valid());
}

#[test]
fn hand_parse_format_defaults() {
    const NOW: i64 = 1_717_761_600_000;
    let cases = [
        ("10", "D", true, "2024-06-10T00:00:00.000Z"),
        ("10", "DD", true, "2024-06-10T00:00:00.000Z"),
        ("15:30", "HH:mm", true, "2024-06-07T15:30:00.000Z"),
        ("2024", "YYYY", true, "2024-01-01T00:00:00.000Z"),
        ("2024-05", "YYYY-MM", true, "2024-05-01T00:00:00.000Z"),
        ("05", "MM", true, "2024-05-01T00:00:00.000Z"),
        ("10 05", "DD MM", true, "2024-05-10T00:00:00.000Z"),
        ("2024 10", "YYYY DD", true, "2024-01-10T00:00:00.000Z"),
        ("2024 05 10", "YYYY MM DD", true, "2024-05-10T00:00:00.000Z"),
        ("2024-02-29", "YYYY-MM-DD", true, "2024-02-29T00:00:00.000Z"),
        ("2023-02-29", "YYYY-MM-DD", false, ""),
        ("2024-02-30", "YYYY-MM-DD", false, ""),
        (
            "2024-01-02 extra",
            "YYYY-MM-DD",
            true,
            "2024-01-02T00:00:00.000Z",
        ),
        (
            "2024-W01-1",
            "GGGG-[W]WW-E",
            true,
            "2024-01-01T00:00:00.000Z",
        ),
        ("2023-366", "YYYY-DDD", false, ""),
        ("2024-366", "YYYY-DDD", true, "2024-12-31T00:00:00.000Z"),
        ("2024-060", "YYYY-DDD", true, "2024-02-29T00:00:00.000Z"),
        ("Jux 02 2024", "MMM D YYYY", false, ""),
        (
            "Janu 02 2024",
            "MMM D YYYY",
            true,
            "2024-01-02T00:00:00.000Z",
        ),
        (
            "12:00:00 PM",
            "hh:mm:ss A",
            true,
            "2024-06-07T12:00:00.000Z",
        ),
        (
            "12:00:00 AM",
            "hh:mm:ss A",
            true,
            "2024-06-07T00:00:00.000Z",
        ),
        ("1700000000", "X", true, "2023-11-14T22:13:20.000Z"),
        ("1700000000123", "x", true, "2023-11-14T22:13:20.123Z"),
    ];
    for (input, picture, ok, want) in cases {
        let m = Moment::parse_format(input.as_bytes(), picture.as_bytes(), NOW);
        assert_eq!(
            m.is_valid(),
            ok,
            "ParseFormat({input:?}, {picture:?}) validity"
        );
        if ok {
            expect_iso(&format!("{input}/{picture}"), m, want);
        }
    }
}

#[test]
fn hand_decode() {
    let cases = [
        ("&amp;", "&"),
        ("&amp", "&"),
        ("&ampamp;", "&amp;"),
        ("&notin", "¬in"),
        ("&notin;", "∉"),
        ("&NotEqualTilde;", "\u{2242}\u{0338}"),
        ("&#39;&#x2F;", "'/"),
        ("&#128;&#159;", "€Ÿ"),
        ("&#0;&#55296;&#1114112;&#x110000;", "���\u{FFFD}"),
        ("&#x;", "&#x;"),
        ("&bogus; & &;", "&bogus; & &;"),
        ("&#x540ab;", "\u{540ab}"),
        ("&#123456789012345678901234567890;", "\u{FFFD}"),
        ("&amp;", "&"),
    ];
    for (input, want) in cases {
        let mut out = Vec::new();
        htmlentity::decode(input.as_bytes(), &mut out);
        assert_eq!(String::from_utf8(out).unwrap(), want, "decode({input:?})");
    }
    // Invalid UTF-8 bytes outside references are copied verbatim.
    let mut out = Vec::new();
    htmlentity::decode(b"a\xff&amp;\xc3", &mut out);
    assert_eq!(out, b"a\xff&\xc3");
}

fn next_rand(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

#[test]
fn fuzz_decode_reference() {
    let mut state: u64 = 0x1234_5678_9abc_def1;
    let alpha = b"&#;xX0123456789abcdefABCDEFampnotinltgtquotapos \xc3\xa9";
    for iter in 0..200_000usize {
        let mut input = Vec::new();
        let r = next_rand(&mut state);
        let mode = r % 8;
        if mode == 1 {
            let n = (next_rand(&mut state) % 40) as usize + 1;
            for _ in 0..n {
                let idx = (next_rand(&mut state) % alpha.len() as u64) as usize;
                input.push(alpha[idx]);
            }
        } else if mode == 2 {
            let mut n = (next_rand(&mut state) % 10) as usize + 1;
            if iter % 997 == 0 {
                n = 1000;
            }
            for _ in 0..n {
                input.push(b'0' + (next_rand(&mut state) % 10) as u8);
            }
            input.push(b'&');
            input.push(b'#');
        } else if mode == 3 {
            let n = (next_rand(&mut state) % 20) as usize + 1;
            for _ in 0..n {
                input.push(match next_rand(&mut state) % 4 {
                    0 => b'&',
                    1 => b'#',
                    2 => b';',
                    _ => b'a',
                });
            }
        } else if mode == 4 {
            let mut n = (next_rand(&mut state) % 100) as usize + 1;
            if iter % 1499 == 0 {
                n = 1000;
            }
            for _ in 0..n {
                input.push((next_rand(&mut state) & 0xff) as u8);
            }
        } else if mode == 5 {
            let n = (next_rand(&mut state) % 30) as usize + 1;
            input.extend(std::iter::repeat_n(b'(', n));
            input.extend(std::iter::repeat_n(b'[', n));
            input.extend(std::iter::repeat_n(b']', n));
        } else if mode == 6 {
            let n = (next_rand(&mut state) % 12) as usize + 1;
            for _ in 0..n {
                input.extend_from_slice(&[0x00, 0x0a, 0xc3, 0xa9, b'&', b'#']);
            }
        } else if mode == 7 {
            let n = (next_rand(&mut state) % 60) as usize + 1;
            for _ in 0..n {
                let idx = (next_rand(&mut state) % alpha.len() as u64) as usize;
                input.push(alpha[idx]);
                if next_rand(&mut state).is_multiple_of(5) {
                    input.push((next_rand(&mut state) & 0xff) as u8);
                }
            }
        }
        let mut out = Vec::new();
        htmlentity::decode(&input, &mut out);
        assert!(
            out.len() <= 32 * (input.len() + 1) + 16,
            "iter {iter}: output {} for input {}",
            out.len(),
            input.len()
        );
    }
}

fn build_fuzz_string(state: &mut u64, iter: usize) -> Vec<u8> {
    const ALPHABET: &[u8] = b"0123456789+-:. /,()[]\\TtZzAaPpMmYyDdSsWwNn&xX\xc3\xa9";
    let mut s = Vec::new();
    let r = next_rand(state);
    let mode = r % 10;
    if mode == 0 {
        return s;
    }
    if mode == 1 {
        let n = (next_rand(state) % 24) as usize + 1;
        for _ in 0..n {
            let idx = (next_rand(state) % ALPHABET.len() as u64) as usize;
            s.push(ALPHABET[idx]);
        }
    } else if mode == 2 {
        let n = if iter.is_multiple_of(997) {
            1000
        } else {
            (next_rand(state) % 12) as usize + 1
        };
        for _ in 0..n {
            s.push(b'0' + (next_rand(state) % 10) as u8);
        }
        if next_rand(state).is_multiple_of(3) {
            s.push(b'-');
            for _ in 0..5 {
                s.push(b'0' + (next_rand(state) % 10) as u8);
            }
        }
    } else if mode == 3 {
        let pics: [&[u8]; 5] = [
            b"YYYY-MM-DD HH:mm:ss Z",
            b"MM/DD/YYYY",
            b"DDDD YYYY",
            b"YYYY-MM-DDTHH:mm:ss.SSSZ",
            b"MMM D, YYYY h:mm A",
        ];
        let idx = (next_rand(state) % pics.len() as u64) as usize;
        s.extend_from_slice(pics[idx]);
    } else if mode == 4 {
        let n = if iter.is_multiple_of(1009) {
            500 + (next_rand(state) % 500) as usize
        } else {
            (next_rand(state) % 80) as usize + 2
        };
        for _ in 0..n {
            s.push(match next_rand(state) % 5 {
                0 => b'[',
                1 => b']',
                2 => b'(',
                3 => b')',
                _ => b'a' + (next_rand(state) % 26) as u8,
            });
        }
    } else if mode == 5 {
        let n = if iter.is_multiple_of(499) {
            1000 + (next_rand(state) % 2000) as usize
        } else {
            (next_rand(state) % 120) as usize + 1
        };
        let idx = (next_rand(state) % ALPHABET.len() as u64) as usize;
        s.extend(std::iter::repeat_n(ALPHABET[idx], n));
    } else if mode == 6 {
        let frags: [&[u8]; 17] = [
            b"Jan", b"2024", b"-", b"/", b":", b"T", b"Z", b" ", b"99", b"Feb", b"EST", b"AM",
            b".", b"+0800", b"(", b")", b"UTC",
        ];
        let count = (next_rand(state) % 10) as usize + 1;
        for _ in 0..count {
            let idx = (next_rand(state) % frags.len() as u64) as usize;
            s.extend_from_slice(frags[idx]);
        }
    } else if mode == 7 {
        let n = (next_rand(state) % 40) as usize + 1;
        for _ in 0..n {
            s.push((next_rand(state) & 0xff) as u8);
        }
    } else if mode == 8 {
        let n = (next_rand(state) % 30) as usize + 1;
        for _ in 0..n {
            let v = next_rand(state);
            if v.is_multiple_of(3) {
                s.extend_from_slice(&[0xc3, 0x80 + (v % 64) as u8]);
            } else if v % 3 == 1 {
                s.extend_from_slice(&[0xe4, 0xb8, 0xad]);
            } else {
                s.push(0x80 + (v % 128) as u8);
            }
        }
    } else {
        let n = (next_rand(state) % 50) as usize + 1;
        for _ in 0..n {
            match next_rand(state) % 10 {
                0 => s.push(b'&'),
                1 => s.push(b'#'),
                2 => s.push(b';'),
                3 => s.push(b'x'),
                r => s.push(b'0' + (r % 10) as u8),
            }
        }
    }
    s
}

#[test]
fn fuzz_public_functions_reference() {
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let pics: [&[u8]; 9] = [
        b"YYYY-MM-DD",
        b"YYYY-MM-DD HH:mm:ss Z",
        b"MMM D, YYYY h:mm A",
        b"X",
        b"x",
        b"DDDD YYYY",
        b"HH:mm",
        b"MM/DD/YYYY",
        b"YYYY-MM-DDTHH:mm:ss.SSSZ",
    ];
    for iter in 0..200_000usize {
        let text = build_fuzz_string(&mut state, iter);
        let _ = Moment::parse(&text, NOW_MS);
        let pidx = (next_rand(&mut state) % pics.len() as u64) as usize;
        let _ = Moment::parse_format(&text, pics[pidx], NOW_MS);
        if text.len() <= 64 || iter % 5000 == 0 {
            let _ = Moment::parse_format(&text, &text, NOW_MS);
        }
        let ms = match next_rand(&mut state) % 8 {
            0 => f64::NAN,
            1 => f64::INFINITY,
            2 => 8.64e15,
            3 => -8.64e15,
            _ => ((next_rand(&mut state) % 2_000_000_000_000) as i64 - 1_000_000_000_000) as f64,
        };
        let m = Moment::from_millis(ms);
        let _ = m.is_valid();
        let _ = m.value_of();
        let _ = m.to_iso_string();
        let _ = m.utc();
        let _ = m.local();
        let mut out = Vec::new();
        m.format(Some(&text), &mut out);
        assert!(
            out.len() <= 256 * (text.len() + 1) + 32,
            "iter {iter}: Format output {} for picture {}",
            out.len(),
            text.len()
        );
        let keep = next_rand(&mut state).is_multiple_of(2);
        let _ = m.with_utc_offset_text(&text, keep);
        let off = match next_rand(&mut state) % 5 {
            0 => ((next_rand(&mut state) % 32) as i64 - 16) as f64,
            1 => 0.5,
            2 => -5.5,
            3 => 1e30,
            _ => ((next_rand(&mut state) % 2000) as i64 - 1000) as f64,
        };
        let m2 = m.with_utc_offset_number(off, keep);
        let mut out4 = Vec::new();
        m2.format(Some(&text), &mut out4);
        let _ = m2.utc();
        let _ = m2.local();
        let mut out5 = Vec::new();
        m2.format_default(&mut out5);
        let _ = m2.to_iso_string();
        let _ = Moment::now(next_rand(&mut state) as i64).is_valid();
        let _ = Moment::invalid().is_valid();
    }
}

#[test]
fn long_inputs_bounded() {
    let digits: Vec<u8> = (0..100_000).map(|i| b'0' + (i % 10) as u8).collect();
    let m = Moment::parse(&digits, NOW_MS);
    assert!(!m.is_valid(), "huge digit string should be invalid");
    let _ = Moment::parse_format(&digits, b"YYYY-MM-DD", NOW_MS);

    let mut nest = vec![b'('; 50_000];
    nest.extend(std::iter::repeat_n(b')', 50_000));
    let _ = Moment::parse(&nest, NOW_MS);

    let mut br = vec![b'['; 50_000];
    br.extend(std::iter::repeat_n(b']', 50_000));
    let valid = Moment::from_millis(1_704_153_600_000i64);
    let out = format_with(valid, &br);
    assert!(out.len() <= 256 * (br.len() + 1) + 32);
    let _ = Moment::parse_format(&br, b"YYYY-MM-DD", NOW_MS);

    let ls = vec![b'L'; 50_000];
    let out2 = format_with(valid, &ls);
    assert!(out2.len() <= 256 * (ls.len() + 1) + 32);
}
