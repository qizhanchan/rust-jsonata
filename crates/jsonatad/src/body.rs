//! Streaming request-body reading with a size cap, in-flight byte budget, and
//! a whole-body deadline.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use hyper::Request;
use hyper::body::{Body, Incoming};
use hyper::header::{CONTENT_LENGTH, TRANSFER_ENCODING};

use crate::budget::{BodyHold, InFlightBudget};
use crate::respond::WireError;

/// Failure while reading a request body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyError {
    /// The streamed body exceeded the configured byte limit.
    TooLarge,
    /// The body crossed the global in-flight byte budget.
    OverBudget,
    /// The whole-body timeout elapsed.
    TimedOut,
    /// The underlying connection/body failed.
    Invalid,
}

/// Reads the whole body, stopping immediately if it exceeds `max` bytes, if
/// reserving in-flight budget fails, or if `timeout` elapses.
pub async fn read_body(
    body: Incoming,
    max: usize,
    timeout: Duration,
    hold: &BodyHold,
    reserve_frames: bool,
) -> Result<Vec<u8>, BodyError> {
    let read = async move {
        let mut body = pin!(body);
        let mut buf = Vec::new();
        loop {
            let frame = std::future::poll_fn(|cx| body.as_mut().poll_frame(cx)).await;
            let Some(frame) = frame else {
                return Ok(buf);
            };
            let frame = frame.map_err(|_| BodyError::Invalid)?;
            if let Some(data) = frame.data_ref() {
                if data.len() > max.saturating_sub(buf.len()) {
                    return Err(BodyError::TooLarge);
                }
                if reserve_frames && !hold.try_add(data.len()) {
                    return Err(BodyError::OverBudget);
                }
                buf.extend_from_slice(data);
            }
        }
    };
    match tokio::time::timeout(timeout, read).await {
        Ok(result) => result,
        Err(_) => Err(BodyError::TimedOut),
    }
}

pub(crate) fn declared_content_length(headers: &hyper::HeaderMap) -> Option<u64> {
    headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

pub(crate) fn request_has_body(req: &Request<Incoming>) -> bool {
    if declared_content_length(req.headers()).is_some_and(|n| n > 0) {
        return true;
    }
    req.headers().contains_key(TRANSFER_ENCODING)
}

pub(crate) async fn read_request_body(
    req: Request<Incoming>,
    max_body: usize,
    timeout: Duration,
    budget: &Arc<InFlightBudget>,
) -> Result<(Vec<u8>, BodyHold), (u16, WireError)> {
    let hold = budget.hold();
    let declared = declared_content_length(req.headers());
    if let Some(declared) = declared {
        if declared > max_body as u64 {
            return Err((
                413,
                WireError::new("payload_too_large", "request body too large"),
            ));
        }
        let Ok(declared_usize) = usize::try_from(declared) else {
            return Err((
                413,
                WireError::new("payload_too_large", "request body too large"),
            ));
        };
        if !hold.try_add(declared_usize) {
            return Err((
                503,
                WireError::new(
                    "inflight_limit_exceeded",
                    "in-flight request body limit exceeded",
                ),
            ));
        }
    }
    let reserve_frames = declared.is_none();
    match read_body(req.into_body(), max_body, timeout, &hold, reserve_frames).await {
        Ok(body) => Ok((body, hold)),
        Err(BodyError::TooLarge) => Err((
            413,
            WireError::new("payload_too_large", "request body too large"),
        )),
        Err(BodyError::OverBudget) => Err((
            503,
            WireError::new(
                "inflight_limit_exceeded",
                "in-flight request body limit exceeded",
            ),
        )),
        Err(BodyError::TimedOut) => {
            Err((408, WireError::new("request_timeout", "request timed out")))
        }
        Err(BodyError::Invalid) => Err((
            400,
            WireError::new("invalid_request", "cannot read request body"),
        )),
    }
}
