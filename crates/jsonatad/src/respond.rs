//! HTTP response building with exact JSON error envelopes and body framing.

use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};

use hyper::body::{Body, Bytes, Frame};
use hyper::header::{
    ALLOW, CONNECTION, CONTENT_LENGTH, CONTENT_TYPE, HeaderName, HeaderValue, RETRY_AFTER,
    WWW_AUTHENTICATE,
};
use hyper::{Response, StatusCode};
use serde::Serialize;

use crate::engine::EngineError;

/// Wire error envelope fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireError {
    /// Machine-readable error code.
    pub code: String,
    /// Human-readable message.
    pub message: String,
    /// Optional source position.
    pub position: Option<i64>,
    /// Optional token.
    pub token: Option<String>,
}

impl WireError {
    /// Creates a simple error without position/token.
    pub fn new(code: &str, message: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            position: None,
            token: None,
        }
    }

    /// Converts an engine error into its wire representation.
    pub fn from_engine(err: EngineError) -> Self {
        Self {
            code: err.code,
            message: err.message,
            position: err.position,
            token: err.token,
        }
    }

    /// The generic internal error (no details).
    pub fn internal() -> Self {
        Self::new("internal_error", "internal error")
    }
}

#[derive(Serialize)]
struct ErrorFields<'a> {
    code: &'a str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    position: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<&'a str>,
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    error: ErrorFields<'a>,
}

/// Encodes an error envelope with serde.
pub fn encode_error(err: &WireError) -> Vec<u8> {
    let envelope = ErrorEnvelope {
        error: ErrorFields {
            code: &err.code,
            message: &err.message,
            position: err.position,
            token: err.token.as_deref(),
        },
    };
    serde_json::to_vec(&envelope).unwrap_or_else(|_| {
        b"{\"error\":{\"code\":\"internal_error\",\"message\":\"internal error\"}}".to_vec()
    })
}

/// A simple in-memory response body.
pub struct FullBody {
    data: Option<Bytes>,
}

impl FullBody {
    /// Creates a body; `None` or an empty slice sends no body bytes.
    pub fn new(data: Option<Bytes>) -> Self {
        Self {
            data: data.filter(|b| !b.is_empty()),
        }
    }
}

impl Body for FullBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        match self.data.take() {
            Some(data) => Poll::Ready(Some(Ok(Frame::data(data)))),
            None => Poll::Ready(None),
        }
    }
}

/// Extra headers occasionally attached to error responses.
#[derive(Default)]
pub struct ExtraHeaders {
    /// `Allow` header for 405 responses.
    pub allow: Option<&'static str>,
    /// `Retry-After` header for 503 responses.
    pub retry_after: Option<&'static str>,
    /// `WWW-Authenticate: Bearer` header for 401 responses.
    pub www_authenticate: bool,
}

impl ExtraHeaders {
    /// No extra headers.
    pub fn none() -> Self {
        Self::default()
    }

    /// Adds an `Allow` header.
    pub fn allow(allow: &'static str) -> Self {
        Self {
            allow: Some(allow),
            ..Self::default()
        }
    }

    /// Adds a `Retry-After` header.
    pub fn retry_after(value: &'static str) -> Self {
        Self {
            retry_after: Some(value),
            ..Self::default()
        }
    }

    /// Adds `WWW-Authenticate: Bearer`.
    pub fn www_authenticate() -> Self {
        Self {
            www_authenticate: true,
            ..Self::default()
        }
    }
}

/// Builds responses, omitting bodies for HEAD while keeping Content-Length.
#[derive(Clone, Copy)]
pub struct Responder {
    head: bool,
}

impl Responder {
    /// Creates a responder for a request with the given HEAD status.
    pub fn new(head: bool) -> Self {
        Self { head }
    }

    /// Builds a response with explicit content type and body.
    pub fn raw(
        &self,
        status: u16,
        content_type: &'static str,
        body: Vec<u8>,
        close: bool,
        extra: ExtraHeaders,
    ) -> Response<FullBody> {
        let len = body.len();
        let payload = if self.head {
            None
        } else {
            Some(Bytes::from(body))
        };
        let mut response = Response::new(FullBody::new(payload));
        *response.status_mut() =
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let headers = response.headers_mut();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
        if let Ok(value) = HeaderValue::from_str(&len.to_string()) {
            headers.insert(CONTENT_LENGTH, value);
        }
        if close {
            headers.insert(CONNECTION, HeaderValue::from_static("close"));
        }
        if let Some(allow) = extra.allow {
            insert_static(headers, ALLOW, allow);
        }
        if let Some(retry_after) = extra.retry_after {
            insert_static(headers, RETRY_AFTER, retry_after);
        }
        if extra.www_authenticate {
            headers.insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }

    /// Builds a JSON response.
    pub fn json(&self, status: u16, body: Vec<u8>, close: bool) -> Response<FullBody> {
        self.raw(
            status,
            "application/json",
            body,
            close,
            ExtraHeaders::none(),
        )
    }

    /// Builds a JSON error response.
    pub fn error(
        &self,
        status: u16,
        err: &WireError,
        close: bool,
        extra: ExtraHeaders,
    ) -> Response<FullBody> {
        let body = encode_error(err);
        self.raw(status, "application/json", body, close, extra)
    }
}

fn insert_static(headers: &mut hyper::HeaderMap, name: HeaderName, value: &'static str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        headers.insert(name, value);
    }
}
