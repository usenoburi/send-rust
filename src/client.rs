use std::sync::Arc;
use std::time::Duration;

use reqwest::{header, Method};
use serde::Serialize;
use serde_json::Value;

use crate::error::{ApiError, Error, ErrorKind};
use crate::resources::{Domains, Emails, Files, Templates, Webhooks};

/// The API this crate talks to unless told otherwise.
pub const DEFAULT_BASE_URL: &str = "https://send.noburi.space";

/// The version of this crate, sent in the `User-Agent` header.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Entry point. Cheap to clone and safe to share between tasks: build one and reuse it.
///
/// ```no_run
/// # async fn run() -> Result<(), noburi_send::Error> {
/// let noburi = noburi_send::Client::from_env()?; // reads NOBURI_SEND_API_KEY
/// let email = noburi
///     .emails()
///     .send(&serde_json::json!({
///         "from": "Acme <hello@acme.com>",
///         "to": "jane@example.com",
///         "subject": "Your verification code",
///         "html": "<p>Your code is <strong>482913</strong></p>",
///     }))
///     .await?;
/// println!("{}", email["id"]);
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    api_key: String,
    base_url: String,
    max_retries: u32,
}

/// Builds a [`Client`].
#[derive(Debug, Default)]
pub struct ClientBuilder {
    api_key: Option<String>,
    base_url: Option<String>,
    timeout: Option<Duration>,
    http: Option<reqwest::Client>,
    max_retries: Option<u32>,
}

impl ClientBuilder {
    /// The API key. Without one, `NOBURI_SEND_API_KEY` then `PULSESEND_API_KEY` are read.
    pub fn api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    /// Another API host, for a local or staging install. The `NOBURI_SEND_BASE_URL` variable is read otherwise.
    pub fn base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = Some(base_url.into());
        self
    }

    /// Time allowed for one request, 30 seconds by default.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Your own `reqwest::Client`, for a custom CA, a proxy or shared connection pool.
    /// It replaces the default one: `timeout` is then yours to set, and the `User-Agent`
    /// is still sent on each request.
    pub fn http_client(mut self, http: reqwest::Client) -> Self {
        self.http = Some(http);
        self
    }

    /// Retries after a network error, a 429 or a 5xx, 2 by default. 0 turns retries off.
    pub fn max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = Some(max_retries);
        self
    }

    pub fn build(self) -> Result<Client, Error> {
        let api_key = self
            .api_key
            .or_else(|| env_any(&["NOBURI_SEND_API_KEY", "PULSESEND_API_KEY"]))
            .ok_or_else(|| {
                Error::Config("pass an API key or set NOBURI_SEND_API_KEY".to_string())
            })?;
        let base_url = self
            .base_url
            .or_else(|| env_any(&["NOBURI_SEND_BASE_URL", "PULSESEND_BASE_URL"]))
            .unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
            .trim_end_matches('/')
            .to_string();

        let http = match self.http {
            Some(http) => http,
            None => reqwest::Client::builder()
                .timeout(self.timeout.unwrap_or(Duration::from_secs(30)))
                .build()
                .map_err(|e| Error::Config(e.to_string()))?,
        };

        Ok(Client {
            inner: Arc::new(Inner {
                http,
                api_key,
                base_url,
                max_retries: self.max_retries.unwrap_or(2),
            }),
        })
    }
}

fn env_any(names: &[&str]) -> Option<String> {
    names
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
}

pub(crate) enum Body {
    None,
    Json(Value),
    Raw {
        bytes: Vec<u8>,
        content_type: String,
    },
}

pub(crate) struct Req {
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Body,
    pub idempotency_key: Option<String>,
    /// Safe to repeat: reads, and writes that carry an idempotency key.
    pub retryable: bool,
}

impl Req {
    pub fn get(path: impl Into<String>) -> Self {
        Self::new(Method::GET, path, true)
    }

    pub fn write(method: Method, path: impl Into<String>) -> Self {
        Self::new(method, path, false)
    }

    fn new(method: Method, path: impl Into<String>, retryable: bool) -> Self {
        Self {
            method,
            path: path.into(),
            query: Vec::new(),
            body: Body::None,
            idempotency_key: None,
            retryable,
        }
    }

    pub fn query(mut self, query: Vec<(String, String)>) -> Self {
        self.query = query;
        self
    }

    pub fn json<T: Serialize + ?Sized>(mut self, body: &T) -> Result<Self, Error> {
        self.body = Body::Json(serde_json::to_value(body)?);
        Ok(self)
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }
}

impl Client {
    /// A client for this API key, with the default settings.
    pub fn new(api_key: impl Into<String>) -> Result<Self, Error> {
        Self::builder().api_key(api_key).build()
    }

    /// A client whose key comes from `NOBURI_SEND_API_KEY` (then `PULSESEND_API_KEY`).
    pub fn from_env() -> Result<Self, Error> {
        Self::builder().build()
    }

    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    pub fn emails(&self) -> Emails<'_> {
        Emails::new(self)
    }

    pub fn domains(&self) -> Domains<'_> {
        Domains::new(self)
    }

    pub fn templates(&self) -> Templates<'_> {
        Templates::new(self)
    }

    pub fn webhooks(&self) -> Webhooks<'_> {
        Webhooks::new(self)
    }

    pub fn files(&self) -> Files<'_> {
        Files::new(self)
    }

    /// Sends a request and returns the decoded JSON (`Null` for a 204).
    pub(crate) async fn request(&self, req: Req) -> Result<Value, Error> {
        let inner = &*self.inner;
        let can_retry = req.retryable || req.idempotency_key.is_some();
        let url = format!("{}/api/v1{}", inner.base_url, req.path);
        let mut attempt = 0u32;

        loop {
            let last = attempt >= inner.max_retries || !can_retry;
            let mut builder = inner
                .http
                .request(req.method.clone(), &url)
                .bearer_auth(&inner.api_key)
                .header(
                    header::USER_AGENT,
                    concat!("noburi-send-rust/", env!("CARGO_PKG_VERSION")),
                )
                .header(header::ACCEPT, "application/json");
            if !req.query.is_empty() {
                builder = builder.query(&req.query);
            }
            if let Some(key) = &req.idempotency_key {
                builder = builder.header("Idempotency-Key", key);
            }
            builder = match &req.body {
                Body::None => builder,
                Body::Json(value) => builder.json(value),
                Body::Raw {
                    bytes,
                    content_type,
                } => builder
                    .header(header::CONTENT_TYPE, content_type)
                    .body(bytes.clone()),
            };

            let response = match builder.send().await {
                Ok(response) => response,
                Err(e) if !last => {
                    let _ = e;
                    tokio::time::sleep(backoff(attempt, None)).await;
                    attempt += 1;
                    continue;
                }
                Err(e) => return Err(Error::Connection(e.to_string())),
            };

            let status = response.status().as_u16();
            let request_id = header_text(&response, "x-request-id");
            let retry_after = header_text(&response, "retry-after")
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|s| *s >= 0.0 && s.is_finite())
                .map(Duration::from_secs_f64);
            let bytes = response
                .bytes()
                .await
                .map_err(|e| Error::Connection(e.to_string()))?;

            if (200..300).contains(&status) {
                if status == 204 || bytes.is_empty() {
                    return Ok(Value::Null);
                }
                return Ok(serde_json::from_slice(&bytes)?);
            }

            if (status == 429 || status >= 500) && !last {
                tokio::time::sleep(backoff(attempt, retry_after)).await;
                attempt += 1;
                continue;
            }

            return Err(api_error(status, &bytes, request_id, retry_after).into());
        }
    }

    /// Walks every page of a list endpoint and returns all the items.
    pub(crate) async fn paginate(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> Result<Vec<Value>, Error> {
        let mut query: Vec<(String, String)> = params
            .iter()
            .filter(|(key, _)| *key != "cursor")
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let mut items = Vec::new();

        loop {
            let page = self.request(Req::get(path).query(query.clone())).await?;
            if let Some(data) = page["data"].as_array() {
                items.extend(data.iter().cloned());
            }
            match (page["has_more"].as_bool(), page["next_cursor"].as_str()) {
                (Some(true), Some(cursor)) if !cursor.is_empty() => {
                    query.retain(|(key, _)| key != "cursor");
                    query.push(("cursor".to_string(), cursor.to_string()));
                }
                _ => return Ok(items),
            }
        }
    }
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the key.
        f.debug_struct("Client")
            .field("base_url", &self.inner.base_url)
            .finish_non_exhaustive()
    }
}

fn header_text(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

/// What the server asked for (at most 30 s), else an exponential delay with a little jitter.
fn backoff(attempt: u32, asked: Option<Duration>) -> Duration {
    if let Some(asked) = asked {
        return asked.min(Duration::from_secs(30));
    }
    let base = (0.5 * f64::from(2u32.saturating_pow(attempt))).min(8.0);
    let jitter = 0.75 + f64::from(uuid::Uuid::new_v4().as_bytes()[0]) / 255.0 * 0.5;
    Duration::from_secs_f64(base * jitter)
}

fn api_error(
    status: u16,
    body: &[u8],
    request_id: Option<String>,
    retry_after: Option<Duration>,
) -> ApiError {
    let parsed: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let error = &parsed["error"];
    let text = |key: &str| error[key].as_str().map(str::to_string);

    ApiError {
        kind: ErrorKind::from_status(status),
        status,
        error_type: text("type").unwrap_or_else(|| "api_error".to_string()),
        code: text("code").unwrap_or_else(|| "unknown".to_string()),
        message: text("message").unwrap_or_else(|| format!("HTTP {status}")),
        param: text("param"),
        doc_url: text("doc_url"),
        request_id,
        retry_after,
    }
}
