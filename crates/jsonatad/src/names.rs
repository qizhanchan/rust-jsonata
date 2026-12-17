//! Rule name validation and filesystem-safe, case-distinct directory names.

/// Uppercase ASCII letters mapped to punctuation that cannot occur in a valid
/// rule name and has no case folding. This keeps `Order` and `order` as
/// different directory names even on case-insensitive file systems.
const UPPER_CODES: &[u8; 26] = b"@$%^&*()+={}[]:;',~<>?|!#\"";

/// Reports whether `name` is a valid rule name: `[A-Za-z0-9._-]{1,128}` and
/// not `.` or `..`.
pub fn valid_name(name: &str) -> bool {
    valid_name_bytes(name.as_bytes())
}

/// Reports whether raw bytes are a valid rule name.
pub fn valid_name_bytes(bytes: &[u8]) -> bool {
    if bytes.is_empty() || bytes.len() > 128 {
        return false;
    }
    if bytes == b"." || bytes == b".." {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-')
}

/// Encodes a valid rule name into a single directory name. Uppercase letters
/// map to distinct punctuation characters, so case variants stay distinct on
/// case-insensitive file systems.
pub fn encode_rule_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for &b in name.as_bytes() {
        if b.is_ascii_uppercase() {
            let idx = usize::from(b - b'A');
            let mapped = UPPER_CODES.get(idx).copied().unwrap_or(b);
            out.push(char::from(mapped));
        } else {
            out.push(char::from(b));
        }
    }
    out
}

/// Decodes a directory name created by [`encode_rule_name`].
pub fn decode_rule_name(encoded: &str) -> Option<String> {
    let mut out = Vec::with_capacity(encoded.len());
    for &b in encoded.as_bytes() {
        if b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-') {
            out.push(b);
            continue;
        }
        let pos = UPPER_CODES.iter().position(|&c| c == b)?;
        let letter = u8::try_from(pos).ok()?.checked_add(b'A')?;
        out.push(letter);
    }
    let name = String::from_utf8(out).ok()?;
    if valid_name(&name) { Some(name) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_names() {
        for ok in ["a", "Order", "order", "a.b_c-9", &"x".repeat(128)] {
            assert!(valid_name(ok), "{ok} should be valid");
        }
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a b",
            "a\nb",
            "a%2Fb",
            "é",
            &"x".repeat(129),
            "a-b!",
        ] {
            assert!(!valid_name(bad), "{bad:?} should be invalid");
        }
    }

    #[test]
    fn encoding_distinguishes_case_and_round_trips() {
        let a = encode_rule_name("Order");
        let b = encode_rule_name("order");
        assert_ne!(a, b);
        assert_ne!(a.to_lowercase(), b.to_lowercase());
        for name in ["Order", "order", "a.b_c-9", &"Z".repeat(128)] {
            let enc = encode_rule_name(name);
            assert!(enc.len() <= 128);
            assert_eq!(decode_rule_name(&enc).as_deref(), Some(name));
        }
    }

    #[test]
    fn decoding_rejects_invalid_directories() {
        assert_eq!(decode_rule_name(""), None);
        assert_eq!(decode_rule_name("a/b"), None);
        assert_eq!(decode_rule_name("é"), None);
        assert_eq!(decode_rule_name("..."), Some("...".into()));
    }
}
