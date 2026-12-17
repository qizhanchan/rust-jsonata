//! Port of the reference implementation's hand-written tests plus extra
//! semantic edge cases.
#![allow(
    clippy::panic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assertions_on_constants
)]

use jsonata_regex::{Budget, Regex, Scratch};

struct Found {
    ok: bool,
    start: usize,
    end: usize,
    text: Vec<u8>,
}

fn find_text(pat: &str, flags: &str, text: &str, from: usize) -> Found {
    let re = match Regex::new(pat.as_bytes(), flags.as_bytes()) {
        Ok(re) => re,
        Err(e) => {
            assert!(false, "Compile({pat:?},{flags:?}): {e}");
            return Found {
                ok: false,
                start: 0,
                end: 0,
                text: Vec::new(),
            };
        }
    };
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1u64 << 50);
    match re.find_at(text.as_bytes(), from, &mut sc, &mut budget) {
        Ok(ok) => {
            if ok {
                let (start, end) = sc.match_span().unwrap_or_default();
                Found {
                    ok,
                    start,
                    end,
                    text: text.as_bytes().get(start..end).unwrap_or(&[]).to_vec(),
                }
            } else {
                Found {
                    ok,
                    start: 0,
                    end: 0,
                    text: Vec::new(),
                }
            }
        }
        Err(e) => {
            assert!(false, "Find({pat:?},{flags:?},{text:?}): {e}");
            Found {
                ok: false,
                start: 0,
                end: 0,
                text: Vec::new(),
            }
        }
    }
}

#[test]
fn javascript_semantics() {
    // $ without m matches only at the very end (not before a final newline).
    assert!(!find_text("a$", "", "a\n", 0).ok);
    let f = find_text("a$", "m", "a\nb", 0);
    assert!(f.ok && f.start == 0 && f.end == 1 && f.text == b"a");
    // Dot excludes \n, \r, U+2028, U+2029.
    for ch in ["\n", "\r", "\u{2028}", "\u{2029}"] {
        assert!(!find_text(".", "", ch, 0).ok);
        assert!(find_text(".", "s", ch, 0).ok);
    }
    // \s includes FEFF but not U+0085.
    assert!(find_text("\\s", "", "\u{feff}", 0).ok);
    assert!(!find_text("\\s", "", "\u{0085}", 0).ok);
    // \d and \w are ASCII only; \b is ASCII.
    assert!(!find_text("\\d", "", "٣", 0).ok);
    assert!(!find_text("\\w", "", "é", 0).ok);
    assert!(!find_text("\\bé", "", "é", 0).ok);
    // Empty classes and negated empty class.
    assert!(!find_text("[]", "", "a", 0).ok);
    let f = find_text("[^]", "", "a", 0);
    assert!(f.ok && f.start == 0 && f.end == 1 && f.text == b"a");
    // Captures inside a repeated group reset per iteration.
    let re = match Regex::new(b"((a)|(b))+", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1u64 << 40);
    let ok = re.find_at(b"ab", 0, &mut sc, &mut budget).unwrap_or(false);
    assert!(ok);
    assert_eq!(sc.group(2), None);
    assert_eq!(sc.group(3), Some((1, 2)));
    // \cX.
    let f = find_text("\\cA", "", "\x01", 0);
    assert!(f.ok && f.text == b"\x01");
    // JavaScript case folding: without u, non-ASCII to ASCII folding is not
    // applied (Kelvin sign); with u it is.
    assert!(!find_text("k", "i", "\u{212a}", 0).ok);
    assert!(find_text("k", "iu", "\u{212a}", 0).ok);
    // Sticky flag.
    assert!(!find_text("a", "y", "ba", 0).ok);
    let f = find_text("a", "y", "ba", 1);
    assert!(f.ok && f.start == 1);
    // Literal prefix scan must try overlapping occurrences.
    let f = find_text("aab", "", "aaab", 0);
    assert!(f.ok && f.start == 1 && f.end == 4);
}

#[test]
fn unicode_case_folding_edge_cases() {
    assert!(!find_text("i", "iu", "\u{131}", 0).ok); // dotless i
    assert!(!find_text("I", "iu", "\u{131}", 0).ok);
    assert!(!find_text("i", "iu", "\u{130}", 0).ok);
    assert!(!find_text("ß", "i", "\u{1e9e}", 0).ok);
    assert!(find_text("ß", "iu", "\u{1e9e}", 0).ok);
    assert!(find_text("s", "iu", "\u{017f}", 0).ok);
    assert!(!find_text("s", "i", "\u{017f}", 0).ok);
    assert!(find_text("σ", "iu", "ς", 0).ok);
    assert!(find_text("µ", "iu", "μ", 0).ok);
    assert!(find_text("[a-z]", "iu", "\u{212a}", 0).ok);
    assert!(!find_text("[a-z]", "i", "\u{212a}", 0).ok);
    let f = find_text("é", "i", "É", 0);
    assert!(f.ok);
    assert!(find_text("[é]", "i", "É", 0).ok);
}

#[test]
fn memo_linear_and_budget() {
    let re = match Regex::new(b"(a+)+$", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut text = vec![b'a'; 2000];
    text.push(b'b');
    let mut sc = Scratch::new();
    let mut budget = Budget::default();
    let ok = re.find_at(&text, 0, &mut sc, &mut budget).unwrap_or(true);
    assert!(!ok);

    let re2 = match Regex::new(b"(a+)+\\1$", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut text2 = vec![b'a'; 40];
    text2.push(b'b');
    let mut sc = Scratch::new();
    let mut budget = Budget::new(200_000);
    let res = re2.find_at(&text2, 0, &mut sc, &mut budget);
    assert!(!matches!(res, Ok(true)));
    match res {
        Err(e) => assert_eq!(e.code(), "U1004"),
        Ok(_) => assert!(false, "expected budget error"),
    }
}

#[test]
fn program_size_limit() {
    assert!(Regex::new(b"(a{1000}){1000}", b"").is_err());
    assert!(Regex::new(b"a{1000000000}", b"").is_err());
    assert!(Regex::new(b"a{1000}", b"").is_ok());
}

fn run_global(
    re: &Regex,
    text: &[u8],
    sc: &mut Scratch,
    budget: &mut Budget,
) -> (u64, usize, Result<(), String>) {
    let before = budget.steps();
    let mut from = 0usize;
    let mut count = 0usize;
    loop {
        match re.find_at(text, from, sc, budget) {
            Err(e) => return (budget.steps() - before, count, Err(e.code().to_string())),
            Ok(false) => break,
            Ok(true) => {
                count += 1;
                let Some((_, end)) = sc.match_span() else {
                    break;
                };
                from = end;
                if from > text.len() {
                    break;
                }
            }
        }
    }
    (budget.steps() - before, count, Ok(()))
}

#[test]
fn global_loop_linear_steps() {
    for pat in ["a+?|b", "(a|b)+?", "\\w+"] {
        let re = match Regex::new(pat.as_bytes(), b"") {
            Ok(r) => r,
            Err(_) => continue,
        };
        let make = |repeats: usize| {
            let mut b = Vec::new();
            for _ in 0..repeats {
                b.extend_from_slice(b"ab,");
            }
            b
        };
        let small = make(20_000);
        let large = make(80_000);
        let mut sc = Scratch::new();
        let mut budget = Budget::new(1u64 << 60);
        let (small_steps, small_count, err1) = run_global(&re, &small, &mut sc, &mut budget);
        assert!(err1.is_ok(), "{pat}: small error {err1:?}");
        budget.reset(1u64 << 60);
        let (large_steps, large_count, err2) = run_global(&re, &large, &mut sc, &mut budget);
        assert!(err2.is_ok(), "{pat}: large error {err2:?}");
        assert!(small_count > 0 && large_count > 0, "{pat}: no matches");
        assert!(
            large_steps <= small_steps * 6 + 10_000,
            "{pat}: steps not linear: small={small_steps} large={large_steps} counts={small_count}/{large_count}"
        );
        assert!(
            small_steps > small_count as u64,
            "{pat}: suspiciously few steps {small_steps} for {small_count} matches"
        );
    }
}

#[test]
fn budget_shared_and_prefilter_charged() {
    let re = match Regex::new(b"[ab]{1000}c", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let text = vec![b'a'; 100_000];
    let mut sc = Scratch::new();
    let mut budget = Budget::new(10_000);
    let res = re.find_at(&text, 0, &mut sc, &mut budget);
    assert!(!matches!(res, Ok(true)));
    match res {
        Err(e) => assert_eq!(e.code(), "U1004"),
        Ok(_) => assert!(false, "expected U1004"),
    }
    assert!(
        (9000..=11000).contains(&budget.steps()),
        "steps={}",
        budget.steps()
    );
    let before = budget.steps();
    let res = re.find_at(&text, 0, &mut sc, &mut budget);
    assert!(!matches!(res, Ok(true)));
    assert!(
        budget.steps() - before <= 2,
        "second call consumed {}",
        budget.steps() - before
    );

    // Prefilter scans also count against the budget.
    let re2 = match Regex::new(b"a", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let x = vec![b'b'; 1000];
    let mut sc = Scratch::new();
    let mut budget = Budget::new(100);
    match re2.find_at(&x, 0, &mut sc, &mut budget) {
        Err(e) => assert_eq!(e.code(), "U1004"),
        _ => assert!(false, "expected prefilter budget exhaustion"),
    }
}

#[test]
fn first_byte_filter_and_case_folding() {
    let mut text = vec![b'x'; 1_000_000];
    let re = match Regex::new(b"hello", b"i") {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1u64 << 60);
    let ok = re
        .find_at(&text, 0, &mut sc, &mut budget)
        .ok()
        .unwrap_or(true);
    assert!(!ok);
    assert!(budget.steps() > 0, "prefilter scan was not charged");
    text.extend_from_slice(b"HeLLo");
    budget.reset(1u64 << 60);
    let ok = re
        .find_at(&text, 990_000, &mut sc, &mut budget)
        .ok()
        .unwrap_or(false);
    assert!(ok && sc.match_span() == Some((1_000_000, 1_000_005)));
}

#[test]
fn unicode_nul_decimal_escape() {
    assert!(Regex::new(b"\\01", b"u").is_err());
    assert!(Regex::new(b"[\\01]", b"u").is_err());
    assert!(Regex::new(b"\\0", b"u").is_ok());
    assert!(Regex::new(b"\\01", b"").is_ok());
    // Annex B legacy octal and identity digit escapes.
    assert!(find_text("\\12", "", "\n", 0).ok);
    assert!(find_text("\\077", "", "?", 0).ok);
    assert!(find_text("\\377", "", "\u{ff}", 0).ok);
    let f = find_text("\\400", "", " 0", 0);
    assert!(f.ok && f.start == 0 && f.end == 2);
    assert!(find_text("\\8", "", "8", 0).ok);
    let f = find_text("\\08", "", "\u{0}8", 0);
    assert!(f.ok && f.start == 0 && f.end == 2);
}

#[test]
fn backref_and_class_cost_charged() {
    let re = match Regex::new(b"(a+)\\1b", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let text = vec![b'a'; 5000];
    let mut sc = Scratch::new();
    let mut budget = Budget::new(200_000);
    let res = re.find_at(&text, 0, &mut sc, &mut budget);
    assert!(!matches!(res, Ok(true)));
    match res {
        Err(e) => assert_eq!(e.code(), "U1004"),
        Ok(_) => assert!(false, "expected U1004"),
    }
    assert!(
        (200_000..=210_000).contains(&budget.steps()),
        "backref steps={}",
        budget.steps()
    );

    let mut pat = vec![b'['];
    pat.extend(std::iter::repeat_n(b'a', 2000));
    pat.push(b']');
    let re2 = match Regex::new(&pat, b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut sc = Scratch::new();
    let mut budget = Budget::new(100);
    let res = re2.find_at(b"a", 0, &mut sc, &mut budget);
    assert!(!matches!(res, Ok(true)));
    match res {
        Err(e) => assert_eq!(e.code(), "U1004"),
        Ok(_) => assert!(false, "expected U1004"),
    }
    assert!(budget.steps() >= 100);

    let re3 = match Regex::new(b"(aaaa)\\1", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1000);
    let ok = re3
        .find_at(b"aaaaaaaa", 0, &mut sc, &mut budget)
        .unwrap_or(false);
    assert!(ok && sc.match_span() == Some((0, 8)));
    assert!(budget.steps() >= 4);
}

#[test]
fn named_groups_and_errors() {
    let re = match Regex::new(b"(?<year>\\d{4})-(?<month>\\d{2})", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    assert_eq!(re.group_count(), 2);
    assert_eq!(re.group_index(b"year"), Some(1));
    assert_eq!(re.group_index(b"month"), Some(2));
    assert_eq!(re.group_index(b"day"), None);
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1u64 << 20);
    let ok = re
        .find_at(b"2024-12", 0, &mut sc, &mut budget)
        .unwrap_or(false);
    assert!(ok);
    assert_eq!(sc.group(0), Some((0, 7)));
    assert_eq!(sc.group(1), Some((0, 4)));
    assert_eq!(sc.group(2), Some((5, 7)));
    assert_eq!(sc.group(3), None);

    let err = match Regex::new(b"(?<x>a)(?<x>b)", b"") {
        Err(e) => e,
        Ok(_) => {
            assert!(false, "duplicate name accepted");
            return;
        }
    };
    assert_eq!(err.code(), "S0300");
    assert_eq!(err.kind(), jsonata_regex::ErrorKind::Syntax);
    assert!(err.offset() <= 20);

    let err = match Regex::new(b"a", b"z") {
        Err(e) => e,
        Ok(_) => {
            assert!(false, "invalid flag accepted");
            return;
        }
    };
    assert_eq!(err.code(), "S0300");
    assert_eq!(err.offset(), 0);

    assert!(Regex::new(b"(?<x>a)\\k<x>", b"").is_ok());
    assert!(Regex::new(b"\\k<missing>", b"u").is_err());
    assert!(Regex::new(b"\\p{L}", b"u").is_err());
    assert!(find_text("\\p{L}", "", "p{L}", 0).ok);
}

#[test]
fn unicode_strictness_and_leniency() {
    assert!(Regex::new(b"]", b"").is_ok());
    assert!(find_text("]", "", "]", 0).ok);
    assert!(Regex::new(b"]", b"u").is_err());
    assert!(Regex::new(b"{", b"").is_ok());
    assert!(Regex::new(b"{", b"u").is_err());
    assert!(Regex::new(b"a{", b"").is_ok());
    assert!(Regex::new(b"a{", b"u").is_err());
    assert!(Regex::new(b"\\-", b"").is_ok());
    assert!(Regex::new(b"\\-", b"u").is_err());
    assert!(Regex::new(b"[\\-]", b"u").is_ok());
    assert!(Regex::new(b"\\c", b"").is_ok());
    assert!(Regex::new(b"\\c", b"u").is_err());
    assert!(Regex::new(b"[\\c]", b"u").is_err());
    let f = find_text("\\c", "", "\\c", 0);
    assert!(f.ok && f.text == b"\\c");
    let f = find_text("[\\c]", "", "abc", 0);
    assert!(f.ok && f.start == 2 && f.end == 3);
    // Quantified lookahead is Annex B leniency only.
    assert!(Regex::new(b"(?=a)*", b"").is_ok());
    assert!(Regex::new(b"(?=a)*", b"u").is_err());
    assert!(Regex::new(b"(?<=a)*", b"").is_err());
}

#[test]
fn wtf8_and_non_bmp() {
    // Lone surrogate pattern and text (WTF-8 ED A0 80 is U+D800).
    let pat = [0xED, 0xA0, 0x80];
    let text = [b'a', 0xED, 0xA0, 0x80, b'b'];
    let re = match Regex::new(&pat, b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1u64 << 20);
    let ok = re.find_at(&text, 0, &mut sc, &mut budget).unwrap_or(false);
    assert!(ok && sc.match_span() == Some((1, 4)));
    // A non-BMP character counts as one character without u too.
    let f = find_text("^.$", "", "😀", 0);
    assert!(f.ok && f.start == 0 && f.end == 4);
    let f = find_text("^.$", "u", "😀", 0);
    assert!(f.ok && f.start == 0 && f.end == 4);
    // Invalid bytes do not panic or loop.
    let mut sc = Scratch::new();
    let mut budget = Budget::new(10_000);
    let re = match Regex::new(b"a", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let _ = re.find_at(&[0xFF, 0x80, 0xC0, 0xF5], 1, &mut sc, &mut budget);
}

fn fuzz_next(state: &mut u64) -> u64 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

#[test]
fn fuzz_public_no_panic() {
    let pattern_runes: [u32; 41] = [
        'a' as u32,
        'b' as u32,
        'c' as u32,
        '0' as u32,
        '1' as u32,
        '(' as u32,
        ')' as u32,
        '[' as u32,
        ']' as u32,
        '{' as u32,
        '}' as u32,
        '*' as u32,
        '+' as u32,
        '?' as u32,
        '|' as u32,
        '^' as u32,
        '$' as u32,
        '.' as u32,
        '\\' as u32,
        '-' as u32,
        '_' as u32,
        ' ' as u32,
        ':' as u32,
        '<' as u32,
        '>' as u32,
        '=' as u32,
        '!' as u32,
        'd' as u32,
        'D' as u32,
        's' as u32,
        'S' as u32,
        'w' as u32,
        'W' as u32,
        'b' as u32,
        'B' as u32,
        'k' as u32,
        'x' as u32,
        'u' as u32,
        'p' as u32,
        0xE9,
        0xD800,
    ];
    let text_runes: [u32; 13] = [
        'a' as u32, 'b' as u32, 'c' as u32, '0' as u32, ' ' as u32, 0x0A, 0x0D, 0xE9, 0xDF, 0x212A,
        0xFEFF, 0xD800, 0x1F600,
    ];
    let flags_list = [
        "", "i", "m", "s", "u", "g", "y", "im", "iu", "ms", "isu", "gy", "imsu",
    ];
    let mut state: u64 = 0x243F_6A88_85A3_08D3;
    for _ in 0..200_000 {
        let mut pb = Vec::new();
        let pn = (fuzz_next(&mut state) % 22) as usize;
        for _ in 0..pn {
            let idx = (fuzz_next(&mut state) % pattern_runes.len() as u64) as usize;
            let r = pattern_runes.get(idx).copied().unwrap_or('a' as u32);
            push_wtf8(&mut pb, r);
        }
        let mut tb = Vec::new();
        let tn = (fuzz_next(&mut state) % 12) as usize;
        for _ in 0..tn {
            let idx = (fuzz_next(&mut state) % text_runes.len() as u64) as usize;
            let r = text_runes.get(idx).copied().unwrap_or('a' as u32);
            push_wtf8(&mut tb, r);
        }
        let fi = (fuzz_next(&mut state) % flags_list.len() as u64) as usize;
        let flags = flags_list.get(fi).copied().unwrap_or("");
        if let Ok(re) = Regex::new(&pb, flags.as_bytes()) {
            let mut sc = Scratch::new();
            let mut budget = Budget::new(20_000);
            let from = (fuzz_next(&mut state) % (tb.len() as u64 + 1)) as usize;
            let _ = re.find_at(&tb, from, &mut sc, &mut budget);
            let mut sc2 = Scratch::new();
            let mut budget2 = Budget::default();
            let _ = re.find_at(&tb, from, &mut sc2, &mut budget2);
        }
    }
}

fn push_wtf8(out: &mut Vec<u8>, r: u32) {
    if r < 0x80 {
        out.push(r as u8);
    } else if r < 0x800 {
        out.push(0xC0 | ((r >> 6) as u8));
        out.push(0x80 | ((r & 0x3F) as u8));
    } else if r < 0x10000 {
        out.push(0xE0 | ((r >> 12) as u8));
        out.push(0x80 | (((r >> 6) & 0x3F) as u8));
        out.push(0x80 | ((r & 0x3F) as u8));
    } else {
        out.push(0xF0 | ((r >> 18) as u8));
        out.push(0x80 | (((r >> 12) & 0x3F) as u8));
        out.push(0x80 | (((r >> 6) & 0x3F) as u8));
        out.push(0x80 | ((r & 0x3F) as u8));
    }
}

#[test]
fn lazy_counted_quantifier_captures() {
    struct Case {
        pat: &'static str,
        flags: &'static str,
        text: &'static str,
        want_match: (usize, usize),
        want_groups: &'static [Option<(usize, usize)>],
    }
    let cases = [
        Case {
            pat: "((.+?){0,2}?)$",
            flags: "",
            text: "αb ",
            want_match: (0, 4),
            want_groups: &[Some((0, 4)), Some((2, 4))],
        },
        Case {
            pat: "((.+?){1,3}?)$",
            flags: "",
            text: "abc",
            want_match: (0, 3),
            want_groups: &[Some((0, 3)), Some((2, 3))],
        },
        Case {
            pat: "((a+?){0,2}?)$",
            flags: "",
            text: "aaa",
            want_match: (0, 3),
            want_groups: &[Some((0, 3)), Some((1, 3))],
        },
        Case {
            pat: "^((.+?){1,2}?)$",
            flags: "im",
            text: "bB",
            want_match: (0, 2),
            want_groups: &[Some((0, 2)), Some((1, 2))],
        },
    ];
    for case in &cases {
        let re = match Regex::new(case.pat.as_bytes(), case.flags.as_bytes()) {
            Ok(r) => r,
            Err(e) => {
                panic!("compile {:?}: {e}", case.pat);
            }
        };
        let mut sc = Scratch::new();
        let mut budget = Budget::new(1u64 << 30);
        let ok = re
            .find_at(case.text.as_bytes(), 0, &mut sc, &mut budget)
            .unwrap_or(false);
        assert!(ok, "no match for {:?} on {:?}", case.pat, case.text);
        assert_eq!(sc.match_span(), Some(case.want_match), "{:?}", case.pat);
        for (i, want) in case.want_groups.iter().enumerate() {
            assert_eq!(sc.group(i + 1), *want, "{:?} group {}", case.pat, i + 1);
        }
    }
}

#[test]
fn global_empty_matches_step_by_character() {
    let re = match Regex::new(b"1*", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let text = "中".as_bytes();
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1u64 << 20);
    assert!(re.find_at(text, 0, &mut sc, &mut budget).unwrap_or(false));
    assert_eq!(sc.match_span(), Some((0, 0)));
    assert_eq!(sc.next_search_start(text), Some(3));
    assert!(re.find_at(text, 3, &mut sc, &mut budget).unwrap_or(false));
    assert_eq!(sc.match_span(), Some((3, 3)));
    assert_eq!(sc.next_search_start(text), None);

    let re = match Regex::new(b"a*", b"") {
        Ok(r) => r,
        Err(_) => return,
    };
    let text = b"a";
    assert!(re.find_at(text, 0, &mut sc, &mut budget).unwrap_or(false));
    assert_eq!(sc.match_span(), Some((0, 1)));
    assert_eq!(sc.next_search_start(text), Some(1));
    assert!(re.find_at(text, 1, &mut sc, &mut budget).unwrap_or(false));
    assert_eq!(sc.match_span(), Some((1, 1)));
    assert_eq!(sc.next_search_start(text), None);
}

#[test]
fn find_at_rounds_from_to_char_boundary() {
    let re = match Regex::new(b".", b"s") {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut sc = Scratch::new();
    let mut budget = Budget::new(1u64 << 20);
    let text = "éa".as_bytes();
    assert!(re.find_at(text, 1, &mut sc, &mut budget).unwrap_or(false));
    assert_eq!(sc.match_span(), Some((2, 3)));
    assert_eq!(sc.next_search_start(text), Some(3));
    let text = "é".as_bytes();
    assert!(!re.find_at(text, 1, &mut sc, &mut budget).unwrap_or(true));
    let text = "😀a".as_bytes();
    assert!(re.find_at(text, 1, &mut sc, &mut budget).unwrap_or(false));
    assert_eq!(sc.match_span(), Some((4, 5)));
    let sticky = match Regex::new(b".", b"sy") {
        Ok(r) => r,
        Err(_) => return,
    };
    let text = "éa".as_bytes();
    assert!(
        sticky
            .find_at(text, 1, &mut sc, &mut budget)
            .unwrap_or(false)
    );
    assert_eq!(sc.match_span(), Some((2, 3)));
    // Malformed bytes do not panic and any returned match starts on a
    // boundary accepted by the decoder.
    let text = [0xFF, 0x80, b'a'];
    if re.find_at(&text, 1, &mut sc, &mut budget).unwrap_or(false) {
        let (start, _) = sc.match_span().unwrap_or((0, 0));
        assert_eq!(start, 2);
    }
}

#[test]
fn bounded_lazy_quantifiers_keep_memoization() {
    let re = match Regex::new(b"(a{1,2}?)+$", b"") {
        Ok(r) => r,
        Err(e) => panic!("compile: {e}"),
    };
    let mut text = vec![b'a'; 2000];
    text.push(b'b');
    let mut sc = Scratch::new();
    let mut budget = Budget::default();
    match re.find_at(&text, 0, &mut sc, &mut budget) {
        Ok(false) => {}
        Ok(true) => panic!("unexpected match"),
        Err(e) => panic!("unexpected error: {e}"),
    }

    let re = match Regex::new(b"(?:(x{0,3}?)y)+$", b"") {
        Ok(r) => r,
        Err(e) => panic!("compile: {e}"),
    };
    let mut text = b"xy".repeat(50_000);
    text.push(b'z');
    let mut sc = Scratch::new();
    let mut budget = Budget::default();
    match re.find_at(&text, 0, &mut sc, &mut budget) {
        Ok(false) => {}
        Ok(true) => panic!("unexpected match"),
        Err(e) => panic!("unexpected error: {e}"),
    }
}
