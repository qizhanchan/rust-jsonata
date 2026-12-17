//! Token regex equivalents used by moment's non-strict format parser.

pub(crate) fn is_digit_at(b: &[u8], i: usize) -> bool {
    matches!(b.get(i), Some(b'0'..=b'9'))
}

pub(crate) fn find_digits(
    rest: &[u8],
    min_d: usize,
    max_d: usize,
    allow_sign: bool,
) -> Option<(usize, usize)> {
    let n = rest.len();
    let mut i = 0;
    while i < n {
        let c = rest[i];
        if allow_sign && (c == b'+' || c == b'-') {
            if is_digit_at(rest, i + 1) {
                let start = i;
                let mut j = i + 1;
                let mut count = 0;
                while j < n && rest[j].is_ascii_digit() && (max_d == 0 || count < max_d) {
                    j += 1;
                    count += 1;
                }
                if count >= min_d {
                    return Some((start, j - start));
                }
            }
            i += 1;
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            let mut j = i;
            let mut count = 0;
            while j < n && rest[j].is_ascii_digit() && (max_d == 0 || count < max_d) {
                j += 1;
                count += 1;
            }
            if count >= min_d {
                return Some((start, j - start));
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    None
}

fn allow_sign_here(rest: &[u8], i: usize) -> bool {
    matches!(rest.get(i), Some(b'+' | b'-')) && is_digit_at(rest, i + 1)
}

pub(crate) fn find_timestamp(rest: &[u8]) -> Option<(usize, usize)> {
    let n = rest.len();
    let mut i = 0;
    while i < n {
        let start = i;
        let mut j = i;
        if allow_sign_here(rest, i) && (rest[i] == b'+' || rest[i] == b'-') {
            j = i + 1;
        }
        let digit_start = j;
        while j < n && rest[j].is_ascii_digit() {
            j += 1;
        }
        if j > digit_start {
            if j + 1 < n && rest[j] == b'.' && rest[j + 1].is_ascii_digit() {
                j += 1;
                let mut count = 0;
                while j < n && rest[j].is_ascii_digit() && count < 3 {
                    j += 1;
                    count += 1;
                }
            }
            return Some((start, j - start));
        }
        i += 1;
    }
    None
}

pub(crate) fn find_short_offset(rest: &[u8]) -> Option<(usize, usize)> {
    let n = rest.len();
    let mut i = 0;
    while i < n {
        if rest[i] == b'Z' || rest[i] == b'z' {
            return Some((i, 1));
        }
        if (rest[i] == b'+' || rest[i] == b'-')
            && i + 2 < n
            && rest[i + 1].is_ascii_digit()
            && rest[i + 2].is_ascii_digit()
        {
            let mut j = i + 3;
            if j + 2 < n
                && rest[j] == b':'
                && rest[j + 1].is_ascii_digit()
                && rest[j + 2].is_ascii_digit()
            {
                j += 3;
            } else if j + 1 < n && rest[j].is_ascii_digit() && rest[j + 1].is_ascii_digit() {
                j += 2;
            }
            return Some((i, j - i));
        }
        i += 1;
    }
    None
}

fn is_word_letter(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'\'' || c >= 0x80
}

pub(crate) fn find_word(rest: &[u8]) -> Option<(usize, usize)> {
    let n = rest.len();
    let mut i = 0;
    while i < n {
        if is_word_letter(rest[i]) {
            let mut j = i;
            let mut count = 0;
            while j < n && is_word_letter(rest[j]) && count < 256 {
                j += 1;
                count += 1;
            }
            return Some((i, j - i));
        }
        if rest[i].is_ascii_digit() {
            let mut j = i;
            let mut count = 0;
            while j < n && rest[j].is_ascii_digit() && count < 256 {
                j += 1;
                count += 1;
            }
            if j < n && is_word_letter(rest[j]) {
                let mut start = i;
                let digit_count = j - i;
                if digit_count >= 256 {
                    let mut k = j;
                    while k < n && rest[k].is_ascii_digit() {
                        k += 1;
                    }
                    if k > i + 256 {
                        start = k - 256;
                    }
                    if k < n && is_word_letter(rest[k]) {
                        let mut end = k;
                        let mut count2 = 0;
                        while end < n && is_word_letter(rest[end]) && count2 < 256 {
                            end += 1;
                            count2 += 1;
                        }
                        return Some((start, end - start));
                    }
                    i = k;
                    continue;
                }
                let mut end = j;
                let mut count2 = 0;
                while end < n && is_word_letter(rest[end]) && count2 < 256 {
                    end += 1;
                    count2 += 1;
                }
                return Some((start, end - start));
            }
            i = j;
            continue;
        }
        i += 1;
    }
    None
}

pub(crate) fn find_meridiem(rest: &[u8]) -> Option<(usize, usize)> {
    let n = rest.len();
    let mut i = 0;
    while i < n {
        let c = rest[i];
        if c == b'a' || c == b'A' || c == b'p' || c == b'P' {
            let mut j = i + 1;
            if j < n && rest[j] == b'.' {
                j += 1;
            }
            if j < n && (rest[j] == b'm' || rest[j] == b'M') {
                j += 1;
            }
            if j < n && rest[j] == b'.' {
                j += 1;
            }
            return Some((i, j - i));
        }
        i += 1;
    }
    None
}

pub(crate) fn find_literal(rest: &[u8], lit: &[u8]) -> Option<(usize, usize)> {
    if lit.is_empty() {
        return Some((0, 0));
    }
    memchr::memmem::find(rest, lit).map(|start| (start, lit.len()))
}

fn starts_with_ci(s: &[u8], name: &[u8]) -> bool {
    match s.get(..name.len()) {
        Some(prefix) => prefix.eq_ignore_ascii_case(name),
        None => false,
    }
}

pub(crate) fn parse_month_name(s: &[u8]) -> Option<usize> {
    const MONTHS: [&[u8]; 12] = [
        b"January",
        b"February",
        b"March",
        b"April",
        b"May",
        b"June",
        b"July",
        b"August",
        b"September",
        b"October",
        b"November",
        b"December",
    ];
    const SHORT: [&[u8]; 12] = [
        b"Jan", b"Feb", b"Mar", b"Apr", b"May", b"Jun", b"Jul", b"Aug", b"Sep", b"Oct", b"Nov",
        b"Dec",
    ];
    (0..12).find(|&i| starts_with_ci(s, MONTHS[i]) || starts_with_ci(s, SHORT[i]))
}

pub(crate) fn parse_weekday_name(s: &[u8]) -> Option<usize> {
    const NAMES: [&[u8]; 7] = [
        b"Sunday",
        b"Monday",
        b"Tuesday",
        b"Wednesday",
        b"Thursday",
        b"Friday",
        b"Saturday",
    ];
    const SHORT: [&[u8]; 7] = [b"Sun", b"Mon", b"Tue", b"Wed", b"Thu", b"Fri", b"Sat"];
    const MIN: [&[u8]; 7] = [b"Su", b"Mo", b"Tu", b"We", b"Th", b"Fr", b"Sa"];
    (0..7).find(|&i| {
        starts_with_ci(s, NAMES[i]) || starts_with_ci(s, SHORT[i]) || starts_with_ci(s, MIN[i])
    })
}

pub(crate) fn parse_int_digits(b: &[u8]) -> (i64, bool) {
    if b.is_empty() {
        return (0, false);
    }
    let mut negative = false;
    let mut i = 0;
    if b[0] == b'-' || b[0] == b'+' {
        negative = b[0] == b'-';
        i += 1;
    }
    if i >= b.len() {
        return (0, false);
    }
    let mut value: i64 = 0;
    let mut overflow = false;
    while i < b.len() {
        let c = b[i];
        if !c.is_ascii_digit() {
            break;
        }
        let digit = i64::from(c - b'0');
        if value > 100_000_000_000_000_000 {
            overflow = true;
        } else {
            value = value * 10 + digit;
        }
        i += 1;
    }
    if overflow {
        value = 100_000_000_000_000_000;
    }
    if negative {
        value = -value;
    }
    (value, true)
}

pub(crate) fn parse_two_digit_year(b: &[u8]) -> i64 {
    let (value, _) = parse_int_digits(b);
    if value > 68 {
        value + 1900
    } else {
        value + 2000
    }
}

pub(crate) fn parse_fraction_ms(b: &[u8]) -> i64 {
    let mut value: i64 = 0;
    let mut count = 0;
    for &c in b {
        if count < 3 && c.is_ascii_digit() {
            value = value * 10 + i64::from(c - b'0');
            count += 1;
        }
    }
    while count < 3 {
        value *= 10;
        count += 1;
    }
    value
}

pub(crate) fn parse_unix_float(input: &[u8]) -> i64 {
    let negative = input.first() == Some(&b'-');
    let sentinel = |negative: bool| {
        if negative {
            -super::calendar::MAX_DATE_ABS - 1
        } else {
            super::calendar::MAX_DATE_ABS + 1
        }
    };
    let Ok(text) = std::str::from_utf8(input) else {
        return sentinel(negative);
    };
    let Ok(parsed) = text.parse::<f64>() else {
        return sentinel(negative);
    };
    if !parsed.is_finite() || parsed > 8_640_000_000_000.0 || parsed < -8_640_000_000_000.0 {
        return sentinel(negative);
    }
    let product = parsed * 1000.0;
    if !product.is_finite()
        || product > super::calendar::MAX_DATE_ABS as f64
        || product < -(super::calendar::MAX_DATE_ABS as f64)
    {
        return sentinel(negative);
    }
    product as i64
}

pub(crate) fn token_parse_kind(tok: &[u8]) -> u8 {
    match tok {
        b"Y" => 1,
        b"YY" => 2,
        b"YYYY" => 3,
        b"YYYYY" | b"YYYYYY" => 4,
        b"y" | b"yy" | b"yyy" | b"yyyy" | b"yo" => 5,
        b"M" | b"MM" => 10,
        b"MMM" | b"MMMM" => 11,
        b"Q" => 12,
        b"D" | b"DD" => 14,
        b"Do" => 15,
        b"DDD" | b"DDDD" => 16,
        b"d" => 18,
        b"dd" | b"ddd" | b"dddd" => 20,
        b"e" => 21,
        b"E" => 22,
        b"w" | b"ww" => 23,
        b"W" | b"WW" => 25,
        b"gg" | b"GG" => 27,
        b"gggg" | b"ggggg" | b"GGGG" | b"GGGGG" => 28,
        b"N" | b"NN" | b"NNN" | b"NNNN" | b"NNNNN" => 29,
        b"A" | b"a" => 30,
        b"H" | b"HH" | b"k" | b"kk" | b"h" | b"hh" | b"m" | b"mm" | b"s" | b"ss" => 31,
        b"S" | b"SS" | b"SSS" | b"SSSS" | b"SSSSS" | b"SSSSSS" | b"SSSSSSS" | b"SSSSSSSS"
        | b"SSSSSSSSS" => 32,
        b"Z" | b"ZZ" => 33,
        b"X" => 34,
        b"x" => 35,
        b"G" | b"g" => 38,
        b"hmm" | b"Hmm" => 36,
        b"hmmss" | b"Hmmss" => 37,
        _ => 0,
    }
}

pub(crate) fn is_known_format_token(tok: &[u8]) -> bool {
    matches!(
        tok,
        b"Y" | b"YY"
            | b"YYYY"
            | b"YYYYY"
            | b"YYYYYY"
            | b"y"
            | b"yy"
            | b"yyy"
            | b"yyyy"
            | b"yo"
            | b"M"
            | b"Mo"
            | b"MM"
            | b"MMM"
            | b"MMMM"
            | b"Q"
            | b"Qo"
            | b"D"
            | b"Do"
            | b"DD"
            | b"DDD"
            | b"DDDo"
            | b"DDDD"
            | b"d"
            | b"do"
            | b"dd"
            | b"ddd"
            | b"dddd"
            | b"e"
            | b"E"
            | b"w"
            | b"wo"
            | b"ww"
            | b"W"
            | b"Wo"
            | b"WW"
            | b"gg"
            | b"GG"
            | b"gggg"
            | b"ggggg"
            | b"GGGG"
            | b"GGGGG"
            | b"A"
            | b"a"
            | b"H"
            | b"HH"
            | b"h"
            | b"hh"
            | b"k"
            | b"kk"
            | b"hmm"
            | b"hmmss"
            | b"Hmm"
            | b"Hmmss"
            | b"m"
            | b"mm"
            | b"s"
            | b"ss"
            | b"S"
            | b"SS"
            | b"SSS"
            | b"SSSS"
            | b"SSSSS"
            | b"SSSSSS"
            | b"SSSSSSS"
            | b"SSSSSSSS"
            | b"SSSSSSSSS"
            | b"z"
            | b"zz"
            | b"Z"
            | b"ZZ"
            | b"X"
            | b"x"
            | b"N"
            | b"NN"
            | b"NNN"
            | b"NNNN"
            | b"NNNNN"
    )
}

fn suffix_ordinal_at(b: &[u8], i: usize) -> bool {
    let (Some(&c0), Some(&c1)) = (b.get(i), b.get(i + 1)) else {
        return false;
    };
    (c0 == b't' && c1 == b'h')
        || (c0 == b's' && c1 == b't')
        || (c0 == b'n' && c1 == b'd')
        || (c0 == b'r' && c1 == b'd')
}

fn find_ordinal_digits(rest: &[u8]) -> Option<(usize, usize)> {
    let n = rest.len();
    let mut i = 0;
    while i < n {
        if rest[i].is_ascii_digit() {
            let mut j = i + 1;
            if is_digit_at(rest, j) {
                j += 1;
            }
            if suffix_ordinal_at(rest, j) {
                j += 2;
            }
            return Some((i, j - i));
        }
        i += 1;
    }
    None
}

fn find_era(rest: &[u8]) -> Option<(usize, usize)> {
    const NAMES: [&[u8]; 4] = [b"Anno Domini", b"Before Christ", b"AD", b"BC"];
    for name in NAMES {
        if starts_with_ci(rest, name) {
            return Some((0, name.len()));
        }
    }
    None
}

pub(crate) fn match_parse_token(tok: &[u8], kind: u8, rest: &[u8]) -> Option<(usize, usize)> {
    match kind {
        1 => find_digits(rest, 1, 0, true),
        2 => find_digits(rest, 1, 2, false),
        3 => find_digits(rest, 1, 4, false),
        4 => find_digits(rest, 1, 6, true),
        5 => find_digits(rest, 1, 0, false),
        10 | 14 | 18 | 21 | 22 | 23 | 25 | 27 => find_digits(rest, 1, 2, false),
        11 | 20 => find_word(rest),
        12 => find_digits(rest, 1, 1, false),
        15 => find_ordinal_digits(rest),
        16 => {
            if tok == b"DDDD" {
                find_digits(rest, 3, 3, false)
            } else {
                find_digits(rest, 1, 3, false)
            }
        }
        28 => {
            if tok == b"gggg" || tok == b"GGGG" {
                find_digits(rest, 1, 4, false)
            } else {
                find_digits(rest, 1, 6, false)
            }
        }
        29 => find_era(rest),
        30 => find_meridiem(rest),
        31 => find_digits(rest, 1, 2, false),
        32 => {
            if tok.len() <= 3 {
                find_digits(rest, 1, 3, false)
            } else {
                find_digits(rest, 1, 0, false)
            }
        }
        33 => find_short_offset(rest),
        34 => find_timestamp(rest),
        35 => find_digits(rest, 1, 0, true),
        36 => find_digits(rest, 3, 4, false),
        37 => find_digits(rest, 5, 6, false),
        38 => find_digits(rest, 1, 0, true),
        _ => None,
    }
}
