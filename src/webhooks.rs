//! Verify webhook deliveries.
//!
//! The `X-PulseSend-Signature` header is `t=<unix>,v1=<hex>`, an HMAC-SHA256 of `<t>.<raw body>`.
//! Pass the body exactly as received, before any JSON parsing.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::error::SignatureError;

/// Name of the header that carries the signature.
pub const SIGNATURE_HEADER: &str = "X-PulseSend-Signature";

/// How far the signature timestamp may be from now, by default.
pub const DEFAULT_TOLERANCE: Duration = Duration::from_secs(300);

/// Checks the signature and returns the parsed event.
pub fn construct_event(
    payload: &[u8],
    header: &str,
    secret: &str,
) -> Result<serde_json::Value, SignatureError> {
    construct_event_at(
        payload,
        header,
        secret,
        DEFAULT_TOLERANCE,
        SystemTime::now(),
    )
}

/// Like [`construct_event`], with your own tolerance and clock.
pub fn construct_event_at(
    payload: &[u8],
    header: &str,
    secret: &str,
    tolerance: Duration,
    now: SystemTime,
) -> Result<serde_json::Value, SignatureError> {
    verify_at(payload, header, secret, tolerance, now)?;
    serde_json::from_slice(payload).map_err(|_| SignatureError("body is not valid JSON"))
}

/// Same check as [`construct_event`], as a boolean.
pub fn verify(payload: &[u8], header: &str, secret: &str) -> bool {
    verify_at(
        payload,
        header,
        secret,
        DEFAULT_TOLERANCE,
        SystemTime::now(),
    )
    .is_ok()
}

fn verify_at(
    payload: &[u8],
    header: &str,
    secret: &str,
    tolerance: Duration,
    now: SystemTime,
) -> Result<(), SignatureError> {
    if header.is_empty() {
        return Err(SignatureError("missing header"));
    }

    let (mut timestamp, mut signature) = (None, None);
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", value)) => timestamp = value.parse::<i64>().ok(),
            Some(("v1", value)) => signature = decode_hex(value),
            _ => {}
        }
    }
    let (Some(timestamp), Some(signature)) = (timestamp, signature) else {
        return Err(SignatureError("malformed header"));
    };

    let now = now
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if now.abs_diff(timestamp) > tolerance.as_secs() {
        return Err(SignatureError("timestamp outside the tolerance"));
    }

    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| SignatureError("invalid secret"))?;
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(payload);

    // verify_slice compares in constant time.
    mac.verify_slice(&signature)
        .map_err(|_| SignatureError("signature does not match"))
}

fn decode_hex(value: &str) -> Option<Vec<u8>> {
    if value.is_empty() || !value.len().is_multiple_of(2) || !value.is_ascii() {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16).ok())
        .collect()
}
