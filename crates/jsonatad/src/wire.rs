//! Request envelopes, path/query parsing, and response body encoding.

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::names::valid_name_bytes;
use crate::respond::WireError;
use crate::store::RuleInfo;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PutEnvelope<'a> {
    #[serde(default, borrow)]
    expression: Option<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DebugEnvelope<'a> {
    #[serde(default, borrow)]
    expression: Option<&'a RawValue>,
    #[serde(default, borrow)]
    input: Option<&'a RawValue>,
    #[serde(default, borrow)]
    bindings: Option<&'a RawValue>,
}

/// Parsed debug-evaluate request with raw input/bindings JSON preserved.
pub struct DebugRequest {
    /// Expression bytes decoded with jsonata-value (WTF-8 preserves lone surrogates).
    pub expression: Vec<u8>,
    /// Raw input JSON bytes; empty means undefined input.
    pub input: Vec<u8>,
    /// Raw bindings JSON object bytes, if supplied.
    pub bindings: Option<Vec<u8>>,
}

fn serde_error(err: &serde_json::Error) -> WireError {
    let text = err.to_string();
    if err.classify() == serde_json::error::Category::Data {
        if text.starts_with("unknown field") {
            WireError::new("invalid_request", "unknown field")
        } else if text.contains("expected struct") {
            WireError::new("invalid_request", "request body must be a JSON object")
        } else {
            WireError::new("invalid_request", "invalid request")
        }
    } else {
        WireError::new("D2001", "invalid JSON")
    }
}

fn decode_expression(raw: &RawValue) -> Result<Vec<u8>, WireError> {
    let bytes = raw.get().as_bytes();
    let mut store = jsonata_value::Store::new(0);
    let value = jsonata_value::decode(&mut store, bytes)
        .map_err(|_| WireError::new("D2001", "invalid JSON"))?;
    match value {
        jsonata_value::Val::Str(s) => Ok(store.bytes(s).to_vec()),
        _ => Err(WireError::new(
            "invalid_request",
            "expression must be a string",
        )),
    }
}

fn is_json_object(raw: &RawValue) -> bool {
    raw.get()
        .as_bytes()
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| *b == b'{')
}

/// Parses a `PUT /v1/rules/{name}` body: `{"expression": "..."}`.
pub fn parse_put_body(body: &[u8], max_expression: usize) -> Result<Vec<u8>, WireError> {
    if body.is_empty() {
        return Err(WireError::new(
            "invalid_request",
            "request body is required",
        ));
    }
    let envelope: PutEnvelope<'_> = serde_json::from_slice(body).map_err(|e| serde_error(&e))?;
    let Some(expression) = envelope.expression else {
        return Err(WireError::new("invalid_request", "expression is required"));
    };
    let bytes = decode_expression(expression)?;
    if bytes.len() > max_expression {
        return Err(WireError::new(
            "expression_too_large",
            "expression exceeds limit",
        ));
    }
    Ok(bytes)
}

/// Parses a `POST /v1/evaluate` body: `{"expression", "input", "bindings"}`.
pub fn parse_debug_body(body: &[u8], max_expression: usize) -> Result<DebugRequest, WireError> {
    if body.is_empty() {
        return Err(WireError::new(
            "invalid_request",
            "request body is required",
        ));
    }
    let envelope: DebugEnvelope<'_> = serde_json::from_slice(body).map_err(|e| serde_error(&e))?;
    let Some(expression) = envelope.expression else {
        return Err(WireError::new("invalid_request", "expression is required"));
    };
    let expression = decode_expression(expression)?;
    if expression.len() > max_expression {
        return Err(WireError::new(
            "expression_too_large",
            "expression exceeds limit",
        ));
    }
    let input = match envelope.input {
        Some(raw) => raw.get().as_bytes().to_vec(),
        None => Vec::new(),
    };
    let bindings = match envelope.bindings {
        Some(raw) => {
            if !is_json_object(raw) {
                return Err(WireError::new(
                    "invalid_request",
                    "bindings must be an object",
                ));
            }
            Some(raw.get().as_bytes().to_vec())
        }
        None => None,
    };
    Ok(DebugRequest {
        expression,
        input,
        bindings,
    })
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(raw: &str) -> Option<Vec<u8>> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hi = hex_val(*bytes.get(i + 1)?)?;
            let lo = hex_val(*bytes.get(i + 2)?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    Some(out)
}

/// Percent-decodes and validates one URL path segment as a rule name.
pub fn decode_rule_path_segment(raw: &str) -> Option<String> {
    let decoded = percent_decode(raw)?;
    if !valid_name_bytes(&decoded) {
        return None;
    }
    String::from_utf8(decoded).ok()
}

/// Parses the optional `version` query parameter.
pub fn parse_version_query(query: Option<&str>) -> Result<Option<u64>, WireError> {
    let Some(query) = query else {
        return Ok(None);
    };
    for pair in query.split('&') {
        let (key, value) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => (pair, ""),
        };
        if key != "version" {
            continue;
        }
        if value.is_empty() {
            return Ok(None);
        }
        let decoded = percent_decode(value)
            .ok_or_else(|| WireError::new("invalid_request", "invalid version"))?;
        if decoded.is_empty() {
            return Ok(None);
        }
        if decoded.len() > 18 || !decoded.iter().all(|b| b.is_ascii_digit()) {
            return Err(WireError::new("invalid_request", "invalid version"));
        }
        let text = std::str::from_utf8(&decoded)
            .map_err(|_| WireError::new("invalid_request", "invalid version"))?;
        let number: u64 = text
            .parse()
            .map_err(|_| WireError::new("invalid_request", "invalid version"))?;
        if number == 0 {
            return Err(WireError::new("invalid_request", "invalid version"));
        }
        return Ok(Some(number));
    }
    Ok(None)
}

/// Encodes `{"version": N}`.
pub fn encode_version_body(version: u64) -> Vec<u8> {
    format!("{{\"version\":{version}}}").into_bytes()
}

/// Encodes a rule version response.
pub fn encode_rule_body(
    name: &str,
    version: u64,
    latest_version: u64,
    created_at: u64,
    expression: &[u8],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(expression.len() + 128);
    out.extend_from_slice(b"{\"name\":");
    jsonata_value::encode_string(&mut out, name.as_bytes());
    out.extend_from_slice(b",\"version\":");
    out.extend_from_slice(version.to_string().as_bytes());
    out.extend_from_slice(b",\"latest_version\":");
    out.extend_from_slice(latest_version.to_string().as_bytes());
    out.extend_from_slice(b",\"created_at\":");
    out.extend_from_slice(created_at.to_string().as_bytes());
    out.extend_from_slice(b",\"expression\":");
    jsonata_value::encode_string(&mut out, expression);
    out.push(b'}');
    out
}

/// Encodes the rule list response.
pub fn encode_rule_list(rules: &[RuleInfo]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rules.len() * 96 + 16);
    out.extend_from_slice(b"{\"rules\":[");
    for (i, info) in rules.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(b"{\"name\":");
        jsonata_value::encode_string(&mut out, info.name.as_bytes());
        out.extend_from_slice(b",\"latest_version\":");
        out.extend_from_slice(info.latest_version.to_string().as_bytes());
        out.extend_from_slice(b",\"version\":");
        out.extend_from_slice(info.latest_version.to_string().as_bytes());
        out.extend_from_slice(b",\"updated_at\":");
        out.extend_from_slice(info.updated_at.to_string().as_bytes());
        out.push(b'}');
    }
    out.extend_from_slice(b"]}");
    out
}

/// Encodes an evaluation result, writing defined result bytes verbatim into
/// the final response body.
pub fn encode_result_body(result: Option<&[u8]>) -> Vec<u8> {
    let Some(bytes) = result else {
        return b"{}".to_vec();
    };
    let mut out = Vec::with_capacity(bytes.len().saturating_add(11));
    out.extend_from_slice(b"{\"result\":");
    out.extend_from_slice(bytes);
    out.push(b'}');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_envelopes_keep_big_numbers_and_reject_unknown_fields() {
        let body = br#"{"expression":"a","input":{"a":9007199254740993},"bindings":{"x":1}}"#;
        let req = parse_debug_body(body, 1024).unwrap();
        assert_eq!(req.expression, b"a");
        assert_eq!(req.input, br#"{"a":9007199254740993}"#);
        assert_eq!(req.bindings.unwrap(), br#"{"x":1}"#);
        assert_eq!(
            parse_debug_body(br#"{"expression":"1","extra":1}"#, 1024)
                .err()
                .unwrap()
                .code,
            "invalid_request"
        );
        assert_eq!(
            parse_debug_body(br#"{"expression":"a","bindings":[]}"#, 1024)
                .err()
                .unwrap()
                .code,
            "invalid_request"
        );
        assert_eq!(
            parse_debug_body(br#"{"expression":"a""#, 1024)
                .err()
                .unwrap()
                .code,
            "D2001"
        );
    }

    #[test]
    fn lone_surrogate_expression_survives() {
        let body = br#"{"expression":"\"\uD800\""}"#;
        let expr = parse_put_body(body, 1024).unwrap();
        // WTF-8 encoding of U+D800 is ED A0 80 inside the JSON string text.
        assert_eq!(expr, b"\"\xED\xA0\x80\"");
    }

    #[test]
    fn put_body_rules() {
        assert_eq!(
            parse_put_body(br#"{"expression":"1 +"}"#, 1024).unwrap(),
            b"1 +"
        );
        let err = parse_put_body(br#"{"expression":"1 + 1"}"#, 4).unwrap_err();
        assert_eq!(err.code, "expression_too_large");
        assert_eq!(
            parse_put_body(br#"{"expression":"1","x":2}"#, 1024)
                .unwrap_err()
                .code,
            "invalid_request"
        );
        assert_eq!(
            parse_put_body(br#"{"expression":1}"#, 1024)
                .unwrap_err()
                .message,
            "expression must be a string"
        );
    }

    #[test]
    fn path_segments_and_versions() {
        assert_eq!(decode_rule_path_segment("Order").unwrap(), "Order");
        assert_eq!(decode_rule_path_segment(".."), None);
        assert_eq!(decode_rule_path_segment("%2e%2e"), None);
        assert_eq!(decode_rule_path_segment("a%2Fb"), None);
        assert_eq!(decode_rule_path_segment("a%00b"), None);
        assert_eq!(decode_rule_path_segment("%E4%B8%AD"), None);
        assert_eq!(parse_version_query(None).unwrap(), None);
        assert_eq!(parse_version_query(Some("version=")).unwrap(), None);
        assert_eq!(parse_version_query(Some("version=2")).unwrap(), Some(2));
        assert!(parse_version_query(Some("version=0")).is_err());
        assert!(parse_version_query(Some("version=abc")).is_err());
    }

    #[test]
    fn encodes_result_bytes_verbatim() {
        assert_eq!(
            encode_result_body(Some(b"9007199254740993")),
            b"{\"result\":9007199254740993}"
        );
        assert_eq!(encode_result_body(None), b"{}");
    }
}
