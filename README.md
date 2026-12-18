# noburi-send

Official Rust client for [Noburi Send](https://send.noburi.space), the transactional email API.

```toml
[dependencies]
noburi-send = "0.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
serde_json = "1"
```

```rust
use noburi_send::Client;

#[tokio::main]
async fn main() -> Result<(), noburi_send::Error> {
    let noburi = Client::from_env()?; // reads NOBURI_SEND_API_KEY

    let email = noburi
        .emails()
        .send(&serde_json::json!({
            "from": "Acme <hello@acme.com>",
            "to": "jane@example.com",
            "subject": "Your verification code",
            "html": "<p>Your code is <strong>482913</strong></p>",
        }))
        .await?;

    println!("{}", email["id"]);
    Ok(())
}
```

- Async (tokio, reqwest with rustls). One `Client` is cheap to clone: build it once and share it.
- Responses are the JSON of the API as it is (`serde_json::Value`). Requests take anything that implements `Serialize`.
- `emails().send` and `emails().batch` generate an `Idempotency-Key`; pass your own with `send_with_key`.
- Reads, and writes that carry a key, are retried on a network error, a 429 or a 5xx, honouring `Retry-After`.
- Custom CA, proxy or shared pool: pass your own `reqwest::Client` with `Client::builder().http_client(...)`.
- Typed errors: match `err.kind()` against `ErrorKind::Validation`, `RateLimit` and so on; `err.api()` gives the status, code, field and request id.
- Webhooks: `noburi_send::webhooks::construct_event(body, header, secret)` checks the `X-PulseSend-Signature` header.

Resources: `emails()`, `domains()`, `templates()`, `webhooks()`, `files()`. Every one has `list`, `all` (follows the cursor) and `get`; the others add `create`, `update`, `delete` and their own actions.

Guide: https://docs.send.noburi.space/send-with-rust
