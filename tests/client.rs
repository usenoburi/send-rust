mod support;

use noburi_send::{Client, Error, ErrorKind};
use serde_json::json;
use support::{json, with_header, Canned, Mock};

fn client(mock: &Mock) -> Client {
    Client::builder()
        .api_key("ps_test_key")
        .base_url(&mock.url)
        .build()
        .unwrap()
}

#[tokio::test]
async fn send_sets_headers_and_generates_an_idempotency_key() {
    let mock = Mock::start(vec![json(202, json!({"id": "em_1", "status": "queued"}))]).await;
    let email = client(&mock)
        .emails()
        .send(&json!({"from": "Acme <hello@acme.com>", "to": "jane@example.com", "subject": "Hi", "text": "Hi"}))
        .await
        .unwrap();

    let raw = mock.request(0);
    let lower = raw.to_lowercase();
    assert_eq!(email["id"], "em_1");
    assert!(raw.starts_with("POST /api/v1/emails HTTP/1.1"));
    assert!(lower.contains("authorization: bearer ps_test_key"));
    assert!(lower.contains("content-type: application/json"));
    assert!(lower.contains(&format!(
        "user-agent: noburi-send-rust/{}",
        noburi_send::VERSION
    )));
    assert!(lower.contains("idempotency-key: "));
    assert!(raw.contains("\"to\":\"jane@example.com\""));
}

#[tokio::test]
async fn send_with_key_uses_the_given_key() {
    let mock = Mock::start(vec![json(202, json!({"id": "em_1"}))]).await;
    client(&mock)
        .emails()
        .send_with_key(&json!({"to": "a@b.co"}), "otp-42")
        .await
        .unwrap();
    assert!(mock
        .request(0)
        .to_lowercase()
        .contains("idempotency-key: otp-42"));
}

#[tokio::test]
async fn base_url_trailing_slash_is_ignored() {
    let mock = Mock::start(vec![json(200, json!({"id": "em_1"}))]).await;
    let c = Client::builder()
        .api_key("k")
        .base_url(format!("{}/", mock.url))
        .build()
        .unwrap();
    c.emails().get("em_1").await.unwrap();
    assert!(mock.request(0).starts_with("GET /api/v1/emails/em_1 "));
}

#[tokio::test]
async fn list_passes_the_query_and_all_follows_the_cursor() {
    let mock = Mock::start(vec![
        json(
            200,
            json!({"data": [{"id": 1}, {"id": 2}], "has_more": true, "next_cursor": "abc"}),
        ),
        json(
            200,
            json!({"data": [{"id": 3}], "has_more": false, "next_cursor": null}),
        ),
    ])
    .await;
    let items = client(&mock)
        .emails()
        .all(&[("limit", "2"), ("status", "delivered")])
        .await
        .unwrap();

    assert_eq!(items.len(), 3);
    assert!(mock
        .request(0)
        .starts_with("GET /api/v1/emails?limit=2&status=delivered "));
    assert!(mock.request(1).contains("cursor=abc"));
}

#[tokio::test]
async fn actions_hit_the_right_paths() {
    let mock = Mock::start((0..5).map(|_| json(200, json!({}))).collect()).await;
    let c = client(&mock);
    c.emails().cancel("em_1").await.unwrap();
    c.domains().verify("dom_1").await.unwrap();
    c.templates().publish("tpl_1").await.unwrap();
    c.webhooks().rotate_secret("wh_1").await.unwrap();
    c.webhooks().test("wh_1").await.unwrap();

    let paths: Vec<String> = (0..5)
        .map(|i| mock.request(i).split(' ').nth(1).unwrap().to_string())
        .collect();
    assert_eq!(
        paths,
        [
            "/api/v1/emails/em_1/cancel",
            "/api/v1/domains/dom_1/verify",
            "/api/v1/templates/tpl_1/publish",
            "/api/v1/webhooks/wh_1/rotate-secret",
            "/api/v1/webhooks/wh_1/test"
        ]
    );
}

#[tokio::test]
async fn a_204_is_ok() {
    let mock = Mock::start(vec![Canned {
        status: 204,
        headers: vec![],
        body: String::new(),
    }])
    .await;
    client(&mock).webhooks().delete("wh_1").await.unwrap();
    assert!(mock.request(0).starts_with("DELETE /api/v1/webhooks/wh_1 "));
}

#[tokio::test]
async fn validation_error_carries_the_details() {
    let body = json!({"error": {"type": "validation_error", "code": "invalid_param", "message": "to is required",
        "param": "to", "doc_url": "https://docs.send.noburi.space/errors#invalid_param"}});
    let mock = Mock::start(vec![with_header(
        json(422, body),
        "X-Request-Id",
        "req_123",
    )])
    .await;
    let err = client(&mock)
        .emails()
        .send(&json!({"subject": "x"}))
        .await
        .unwrap_err();

    let api = err.api().expect("an API error");
    assert_eq!(err.kind(), Some(ErrorKind::Validation));
    assert_eq!(
        (api.status, api.code.as_str(), api.param.as_deref()),
        (422, "invalid_param", Some("to"))
    );
    assert_eq!(api.request_id.as_deref(), Some("req_123"));
    assert_eq!(api.message, "to is required");
}

#[tokio::test]
async fn statuses_map_to_kinds() {
    for (status, kind) in [
        (401, ErrorKind::Authentication),
        (402, ErrorKind::InsufficientCredits),
        (403, ErrorKind::Permission),
        (404, ErrorKind::NotFound),
        (409, ErrorKind::Idempotency),
        (418, ErrorKind::Other),
    ] {
        let mock = Mock::start(vec![json(status, json!({"error": {"message": "boom"}}))]).await;
        let err = client(&mock).emails().get("em_1").await.unwrap_err();
        assert_eq!(err.kind(), Some(kind), "status {status}");
    }
}

#[tokio::test]
async fn a_non_json_error_body_still_errors() {
    let mock = Mock::start(vec![Canned {
        status: 404,
        headers: vec![],
        body: "<html>nope</html>".into(),
    }])
    .await;
    let err = client(&mock).emails().get("em_1").await.unwrap_err();
    assert_eq!(err.api().unwrap().message, "HTTP 404");
}

#[tokio::test]
async fn reads_are_retried_on_5xx() {
    let mock = Mock::start(vec![
        with_header(json(503, json!({})), "Retry-After", "0"),
        json(200, json!({"id": "em_1"})),
    ])
    .await;
    let email = client(&mock).emails().get("em_1").await.unwrap();
    assert_eq!(email["id"], "em_1");
    assert_eq!(mock.count(), 2);
}

#[tokio::test]
async fn gives_up_after_max_retries() {
    let busy = || with_header(json(500, json!({})), "Retry-After", "0");
    let mock = Mock::start(vec![busy(), busy(), busy()]).await;
    assert!(client(&mock).emails().get("em_1").await.is_err());
    assert_eq!(mock.count(), 3);
}

#[tokio::test]
async fn rate_limit_error_exposes_retry_after() {
    let mock = Mock::start(vec![with_header(
        json(429, json!({"error": {"message": "slow down"}})),
        "Retry-After",
        "7",
    )])
    .await;
    let c = Client::builder()
        .api_key("k")
        .base_url(&mock.url)
        .max_retries(0)
        .build()
        .unwrap();
    let err = c.emails().get("em_1").await.unwrap_err();
    assert_eq!(err.kind(), Some(ErrorKind::RateLimit));
    assert_eq!(
        err.api().unwrap().retry_after,
        Some(std::time::Duration::from_secs(7))
    );
}

#[tokio::test]
async fn a_write_without_a_key_is_not_retried() {
    let mock = Mock::start(vec![json(503, json!({}))]).await;
    assert!(client(&mock)
        .domains()
        .create(&json!({"name": "acme.com"}))
        .await
        .is_err());
    assert_eq!(mock.count(), 1);
}

#[tokio::test]
async fn a_send_is_retried_with_the_same_key() {
    let mock = Mock::start(vec![
        with_header(json(503, json!({})), "Retry-After", "0"),
        json(202, json!({"id": "em_1"})),
    ])
    .await;
    client(&mock)
        .emails()
        .send(&json!({"to": "a@b.co"}))
        .await
        .unwrap();

    let key = |i: usize| {
        mock.request(i)
            .to_lowercase()
            .lines()
            .find(|l| l.starts_with("idempotency-key:"))
            .unwrap()
            .to_string()
    };
    assert_eq!(mock.count(), 2);
    assert_eq!(key(0), key(1));
}

#[tokio::test]
async fn network_failures_become_connection_errors() {
    let port = {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        l.local_addr().unwrap().port()
    };
    let c = Client::builder()
        .api_key("k")
        .base_url(format!("http://127.0.0.1:{port}"))
        .max_retries(0)
        .build()
        .unwrap();
    assert!(matches!(
        c.emails().get("em_1").await,
        Err(Error::Connection(_))
    ));
}

#[tokio::test]
async fn upload_builds_a_multipart_body() {
    let mock = Mock::start(vec![json(201, json!({"id": "file_1"}))]).await;
    client(&mock)
        .files()
        .upload(b"hello".to_vec(), "a.txt", "text/plain")
        .await
        .unwrap();
    let raw = mock.request(0);
    assert!(raw
        .to_lowercase()
        .contains("content-type: multipart/form-data; boundary=noburi-"));
    assert!(raw.contains("filename=\"a.txt\""));
    assert!(raw.contains("hello"));
}

#[test]
fn a_key_is_required() {
    std::env::remove_var("NOBURI_SEND_API_KEY");
    std::env::remove_var("PULSESEND_API_KEY");
    assert!(matches!(Client::from_env(), Err(Error::Config(_))));
}

#[test]
fn debug_never_prints_the_key() {
    let c = Client::new("ps_live_secret_value").unwrap();
    assert!(!format!("{c:?}").contains("secret_value"));
}
