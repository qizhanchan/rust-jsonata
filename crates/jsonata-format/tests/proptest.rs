#![forbid(unsafe_code)]
//! Arbitrary pictures, texts, options and numbers never panic.

use jsonata_format::{
    NumberOptions, format_datetime, format_integer, format_number, parse_datetime, parse_integer,
};
use jsonata_value::{Store, Val, parse_number};
use proptest::prelude::*;

fn byte_string() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..32)
}

fn picture_string() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        byte_string(),
        prop::collection::vec(
            prop::sample::select(vec![
                b'[', b']', b'0', b'1', b'9', b'#', b'.', b',', b';', b'%', b'e', b'-', b'+', b':',
                b' ', b'Y', b'M', b'D', b'd', b'F', b'W', b'w', b'X', b'x', b'H', b'h', b'P', b'm',
                b's', b'f', b'Z', b'z', b'C', b'E', b'N', b'n', b'I', b'i', b'A', b'a', b'o', b't',
                b'c', b'*', b'O', b'P',
            ]),
            0..40
        )
        .prop_map(|v| v.into_iter().collect()),
        prop::collection::vec(
            prop::sample::select(vec!['[', ']', '0', 'Y', ',', '-', 'N', 'n', 'f', 'Z']),
            0..40
        )
        .prop_map(|v| v
            .into_iter()
            .flat_map(|c| c.to_string().into_bytes())
            .collect()),
    ]
}

fn text_string() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        byte_string(),
        prop::collection::vec(
            prop::sample::select(
                "012789abcXYZ \t\n-+.,:/\\htsndroeAMPTHERS\u{0661}\u{0660}\u{066c}\u{ff11}éß"
                    .chars()
                    .collect::<Vec<_>>()
            ),
            0..24
        )
        .prop_map(|v| v.into_iter().collect::<String>().into_bytes()),
    ]
}

fn option_string() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "",
        ".",
        ",",
        " ",
        "e",
        "E",
        "#",
        "@",
        "0",
        "\u{0660}",
        "\u{664}",
        "\u{2030}",
        "%",
        "pct",
        "pm",
        "INF",
        "NaN",
        "nan",
        "unendlich",
        "keine Zahl",
        "|",
        ";",
        "-",
        "~",
        "−",
        "\u{066b}",
        "\u{066c}",
        "12",
        "\u{1F600}",
    ])
    .prop_map(str::to_string)
}

fn options() -> impl Strategy<Value = NumberOptions> {
    (
        option_string(),
        option_string(),
        option_string(),
        option_string(),
        option_string(),
        option_string(),
        option_string(),
        option_string(),
        option_string(),
        option_string(),
        option_string(),
    )
        .prop_map(
            |(
                decimal_separator,
                grouping_separator,
                exponent_separator,
                infinity,
                minus_sign,
                nan,
                percent,
                per_mille,
                zero_digit,
                digit,
                pattern_separator,
            )| NumberOptions {
                decimal_separator,
                grouping_separator,
                exponent_separator,
                infinity,
                minus_sign,
                nan,
                percent,
                per_mille,
                zero_digit,
                digit,
                pattern_separator,
            },
        )
}

fn number_val() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        any::<i64>().prop_map(|x| x.to_string().into_bytes()),
        any::<f64>().prop_map(|f| {
            if f.is_nan() {
                b"NaN".to_vec()
            } else if f.is_infinite() {
                if f > 0.0 {
                    b"Infinity".to_vec()
                } else {
                    b"-Infinity".to_vec()
                }
            } else {
                format!("{f}").into_bytes()
            }
        }),
        prop::sample::select(vec![
            b"0".to_vec(),
            b"-1234.567".to_vec(),
            b"1e-8".to_vec(),
            b"1e30".to_vec(),
            b"9007199254740993".to_vec(),
            b"1e400".to_vec(),
            b"-1e-400".to_vec(),
            b"123456789012345678901234567890".to_vec(),
            b"0.0000001".to_vec(),
        ]),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn public_functions_never_panic(
        pic in picture_string(),
        text in text_string(),
        opts in options(),
        num_text in number_val(),
        ms in any::<i64>(),
        tz in prop::option::of(text_string()),
        now in any::<i64>(),
        pic2 in prop::option::of(picture_string()),
    ) {
        let mut store = Store::new(1 << 30);
        let v = match num_text.as_slice() {
            b"NaN" => Val::Num(f64::NAN),
            b"Infinity" => Val::Num(f64::INFINITY),
            b"-Infinity" => Val::Num(f64::NEG_INFINITY),
            _ => parse_number(&mut store, &num_text).unwrap_or(Val::Undef),
        };
        let mut out = Vec::new();
        if format_number(&store, v, &pic, &opts, &mut out).is_ok() {
            prop_assert!(out.len() <= 8_000_000);
        }
        out.clear();
        if format_integer(&store, v, &pic, &mut out).is_ok() {
            prop_assert!(out.len() <= 8_000_000);
        }
        let _ = parse_integer(&mut store, &text, &pic);
        out.clear();
        let tz_ref = tz.as_deref();
        if format_datetime(ms, Some(&pic), tz_ref, &mut out).is_ok() {
            prop_assert!(out.len() <= 8_000_000);
        }
        out.clear();
        if format_datetime(ms, None, tz_ref, &mut out).is_ok() {
            prop_assert!(out.len() <= 8_000_000);
        }
        let _ = parse_datetime(&text, pic2.as_deref(), now);
        let _ = parse_datetime(&text, Some(&pic), now);
    }
}
