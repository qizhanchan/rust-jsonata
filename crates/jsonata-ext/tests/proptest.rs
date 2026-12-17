//! Property tests: arbitrary text and format bytes never panic.

use jsonata_ext::{htmlentity, moment::Moment};
use proptest::prelude::*;

proptest! {
    #[test]
    fn moment_bytes_never_panic(
        text in prop::collection::vec(any::<u8>(), 0..160),
        picture in prop::collection::vec(any::<u8>(), 0..160),
        now in any::<i64>(),
        ms in any::<f64>(),
        offset in any::<f64>(),
        keep in any::<bool>(),
    ) {
        let a = Moment::parse(&text, now);
        let b = Moment::parse_format(&text, &picture, now);
        let c = Moment::parse_format(&picture, &text, now);
        let d = Moment::from_millis(ms);
        for m in [a, b, c, d] {
            let _ = m.is_valid();
            let _ = m.value_of();
            let _ = m.unix();
            let _ = m.utc_offset();
            let _ = m.to_iso_string();
            let _ = m.utc();
            let _ = m.local();
            let _ = m.with_utc_offset_text(&text, keep);
            let _ = m.with_utc_offset_number(offset, keep);
            let _ = m.with_utc_offset(offset, keep);
            let mut out = Vec::new();
            m.format(None, &mut out);
            let mut out2 = Vec::new();
            m.format(Some(&picture), &mut out2);
            let mut out3 = Vec::new();
            m.format(Some(&text), &mut out3);
        }
    }

    #[test]
    fn decode_bytes_never_panic(
        input in prop::collection::vec(any::<u8>(), 0..256),
    ) {
        let mut out = Vec::new();
        htmlentity::decode(&input, &mut out);
        prop_assert!(out.len() <= 32 * (input.len() + 1) + 16);
    }

    #[test]
    fn decode_wtf8_never_panic(
        chunks in prop::collection::vec(
            prop_oneof![
                any::<u8>().prop_map(|b| vec![b]),
                (0xA0u8..=0xBF, 0x80u8..=0xBF).prop_map(|(a, b)| vec![0xED, a, b]),
            ],
            0..128,
        ),
    ) {
        let mut bytes = Vec::new();
        for chunk in chunks {
            bytes.extend_from_slice(&chunk);
        }
        let mut out = Vec::new();
        htmlentity::decode(&bytes, &mut out);
    }
}
