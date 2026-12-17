//! Property tests ensuring arbitrary inputs never panic.

use jsonata_parser::parse;
use proptest::prelude::*;

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = parse(&data);
    }

    #[test]
    fn mutated_valid_expressions_never_panic(
        base in prop::sample::select(vec![
            "a+1",
            "foo.bar[0]",
            "λ($x)<n:n>{$x*2}",
            "«text {a}»",
            "$f(?, 1)",
            "/a+/i",
            "a{b:c}",
            "a^(b, >c)",
            "a@$x#$i",
            "a{b:c}.d[0] ?? $exists(a)",
        ]),
        edits in proptest::collection::vec(
            prop::sample::select(vec![
                ".", "[", "]", "(", ")", "{", "}", "@$x", "#$i", "%", "^(", ",", ":",
                ":=", "?", "?:", "??", "~>", "|", "and", "or", "in", "function($x){$x}",
                "`q`", "1.5e3", "/a+/i", "\"s\"", "\\", "😀", ";", "<s:n>", " ",
            ]),
            0..16
        ),
        positions in proptest::collection::vec(any::<usize>(), 0..16),
    ) {
        let mut text = base.to_string();
        for (edit, pos) in edits.iter().zip(positions.iter()) {
            let mut at = pos % (text.len() + 1);
            while !text.is_char_boundary(at) {
                at -= 1;
            }
            text.insert_str(at, edit);
        }
        let _ = parse(text.as_bytes());
    }
}
