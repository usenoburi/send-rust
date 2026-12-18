use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use noburi_send::webhooks::{construct_event, construct_event_at, verify};
use sha2::Sha256;

const SECRET: &str = "whsec_test";
const BODY: &[u8] = br#"{"type":"email.delivered","data":{"id":"em_1"}}"#;

fn header(timestamp: u64, body: &[u8], secret: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{timestamp}.").as_bytes());
    mac.update(body);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("t={timestamp},v1={hex}")
}

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

const NOW: u64 = 1_800_000_000;

#[test]
fn a_valid_signature_returns_the_event() {
    let event = construct_event_at(
        BODY,
        &header(NOW, BODY, SECRET),
        SECRET,
        Duration::from_secs(300),
        at(NOW),
    )
    .unwrap();
    assert_eq!(event["type"], "email.delivered");
}

#[test]
fn the_current_time_is_used_by_default() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let h = header(now, BODY, SECRET);
    assert!(construct_event(BODY, &h, SECRET).is_ok());
    assert!(verify(BODY, &h, SECRET));
}

#[test]
fn a_wrong_secret_or_a_tampered_body_is_rejected() {
    let tol = Duration::from_secs(300);
    assert!(construct_event_at(BODY, &header(NOW, BODY, "other"), SECRET, tol, at(NOW)).is_err());
    let tampered = br#"{"type":"email.delivered","data":{"id":"em_2"}}"#;
    assert!(
        construct_event_at(tampered, &header(NOW, BODY, SECRET), SECRET, tol, at(NOW)).is_err()
    );
}

#[test]
fn an_old_timestamp_is_rejected_unless_the_tolerance_allows_it() {
    let old = header(NOW - 301, BODY, SECRET);
    assert!(construct_event_at(BODY, &old, SECRET, Duration::from_secs(300), at(NOW)).is_err());
    assert!(construct_event_at(BODY, &old, SECRET, Duration::from_secs(600), at(NOW)).is_ok());
}

#[test]
fn missing_or_malformed_headers_are_rejected() {
    for bad in [
        "",
        "garbage",
        "t=abc,v1=ff",
        "t=1",
        "t=1,v1=zz",
        "t=1,v1=abc",
    ] {
        assert!(!verify(BODY, bad, SECRET), "{bad:?}");
    }
}
