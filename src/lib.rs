//! Official Rust client for [Noburi Send](https://send.noburi.space), the transactional email API.
//!
//! ```no_run
//! # async fn run() -> Result<(), noburi_send::Error> {
//! use noburi_send::{Client, ErrorKind};
//!
//! let noburi = Client::from_env()?; // reads NOBURI_SEND_API_KEY
//!
//! match noburi
//!     .emails()
//!     .send(&serde_json::json!({
//!         "from": "Acme <hello@acme.com>",
//!         "to": "jane@example.com",
//!         "subject": "Your verification code",
//!         "html": "<p>Your code is <strong>482913</strong></p>",
//!     }))
//!     .await
//! {
//!     Ok(email) => println!("{}", email["id"]),
//!     Err(e) if e.kind() == Some(ErrorKind::Validation) => {
//!         let api = e.api().unwrap();
//!         eprintln!("bad field {:?}: {}", api.param, api.message);
//!     }
//!     Err(e) => return Err(e),
//! }
//! # Ok(()) }
//! ```
//!
//! Responses are the JSON of the API as it is ([`serde_json::Value`]). Requests take anything
//! that implements `Serialize`, so `json!`, a struct or a map all work.
//!
//! - **Idempotency:** `emails().send` and `emails().batch` generate an `Idempotency-Key`, so a retry
//!   never sends twice. Pass your own with `send_with_key`.
//! - **Retries:** reads, and writes that carry a key, are retried on a network error, a 429 or a 5xx,
//!   honouring `Retry-After`.
//! - **Webhooks:** see [`webhooks::construct_event`].

mod client;
mod error;
mod resources;
pub mod webhooks;

pub use client::{Client, ClientBuilder, DEFAULT_BASE_URL, VERSION};
pub use error::{ApiError, Error, ErrorKind, SignatureError};
pub use resources::{Domains, Emails, Files, Query, Templates, Webhooks};
