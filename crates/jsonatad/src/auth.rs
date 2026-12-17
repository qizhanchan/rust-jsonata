//! Bearer-token authentication with redacted secret storage.

use std::fmt;
use std::sync::Arc;

use hyper::HeaderMap;
use hyper::header::AUTHORIZATION;
use subtle::ConstantTimeEq;

const BEARER_PREFIX: &[u8] = b"Bearer ";

#[derive(Clone)]
struct SecretInner {
    expected: Vec<u8>,
}

/// A bearer token that never exposes itself through `Debug`.
#[derive(Clone, Default)]
pub struct SecretToken {
    inner: Option<Arc<SecretInner>>,
}

impl SecretToken {
    /// Creates a token from the environment value. Empty means disabled.
    pub fn new(token: Option<String>) -> Result<Self, String> {
        let Some(token) = token.filter(|t| !t.is_empty()) else {
            return Ok(Self { inner: None });
        };
        if token.bytes().any(|b| b < 0x20 || b == 0x7f) {
            return Err("JSONATAD_TOKEN contains control characters".into());
        }
        let mut expected = Vec::with_capacity(BEARER_PREFIX.len() + token.len());
        expected.extend_from_slice(BEARER_PREFIX);
        expected.extend_from_slice(token.as_bytes());
        // Drop the raw token immediately; only the precomputed header value is
        // kept, which is still wrapped so Debug remains redacted.
        drop(token);
        Ok(Self {
            inner: Some(Arc::new(SecretInner { expected })),
        })
    }

    /// Returns whether a token is configured.
    pub fn is_enabled(&self) -> bool {
        self.inner.is_some()
    }

    /// Checks an `Authorization` header in constant time.
    pub fn check(&self, headers: &HeaderMap) -> bool {
        let Some(secret) = &self.inner else {
            return true;
        };
        let mut values = headers.get_all(AUTHORIZATION).iter();
        let Some(first) = values.next() else {
            return false;
        };
        if values.next().is_some() {
            return false;
        }
        let candidate = first.as_bytes();
        // ConstantTimeEq compares equal-length slices in constant time. The
        // length itself is not secret in a meaningful way for bearer headers,
        // and unequal lengths are rejected before the comparison loop.
        bool::from(candidate.ct_eq(secret.expected.as_slice()))
    }
}

impl fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretToken(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::header::HeaderValue;

    fn headers(value: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        if let Ok(v) = HeaderValue::from_str(value) {
            h.insert(AUTHORIZATION, v);
        }
        h
    }

    #[test]
    fn accepts_exact_bearer_token() {
        let token = SecretToken::new(Some("secret".into())).unwrap();
        assert!(token.check(&headers("Bearer secret")));
        assert!(!token.check(&headers("Bearer secre")));
        assert!(!token.check(&headers("Bearer secretx")));
        assert!(!token.check(&headers("Basic secret")));
        assert!(!token.check(&HeaderMap::new()));
    }

    #[test]
    fn disabled_token_allows_everyone() {
        let token = SecretToken::new(None).unwrap();
        assert!(token.check(&HeaderMap::new()));
        let token = SecretToken::new(Some(String::new())).unwrap();
        assert!(token.check(&HeaderMap::new()));
    }

    #[test]
    fn debug_is_redacted_and_control_chars_rejected() {
        let token = SecretToken::new(Some("top-secret".into())).unwrap();
        let dbg = format!("{token:?}");
        assert!(!dbg.contains("top-secret"));
        assert!(dbg.contains("redacted"));
        assert!(SecretToken::new(Some("a\nb".into())).is_err());
        assert!(SecretToken::new(Some("a\u{7f}b".into())).is_err());
    }
}
