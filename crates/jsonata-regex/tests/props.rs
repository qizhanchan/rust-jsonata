//! Property tests: arbitrary pattern/text bytes never panic or loop.

use jsonata_regex::{Budget, Regex, Scratch};
use proptest::prelude::*;

fn flags_strategy() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(
        prop_oneof![
            Just(b'i'),
            Just(b'm'),
            Just(b's'),
            Just(b'u'),
            Just(b'g'),
            Just(b'y'),
            Just(b'x'),
        ],
        0..4,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(384))]

    #[test]
    fn arbitrary_pattern_and_text_bytes(
        pat in proptest::collection::vec(any::<u8>(), 0..48),
        flags in flags_strategy(),
        text in proptest::collection::vec(any::<u8>(), 0..64),
        from in any::<usize>(),
    ) {
        if let Ok(re) = Regex::new(&pat, &flags) {
            let mut sc = Scratch::new();
            let mut budget = Budget::new(20_000);
            let from = from % (text.len() + 1);
            let _ = re.find_at(&text, from, &mut sc, &mut budget);
        }
    }

    #[test]
    fn structured_patterns(
        pat in proptest::collection::vec(
            prop::sample::select(b"abcAB01 ()[]{}*+?|^$.\\\\\\-,:=!<>dwsWSbBknxuip_".to_vec()),
            0..40,
        ),
        flags in flags_strategy(),
        text in proptest::collection::vec(
            prop::sample::select("abAB01 \n\r\té中-_.ßΩ".chars().collect::<Vec<_>>()),
            0..40,
        ),
        from in 0usize..64,
    ) {
        let text_bytes: String = text.iter().collect();
        if let Ok(re) = Regex::new(&pat, &flags) {
            let mut sc = Scratch::new();
            let mut budget = Budget::new(50_000);
            let from = from % (text_bytes.len() + 1);
            let _ = re.find_at(text_bytes.as_bytes(), from, &mut sc, &mut budget);
        }
    }
}
