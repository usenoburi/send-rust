use reqwest::Method;
use serde::Serialize;
use serde_json::Value;

use crate::client::{Body, Client, Req};
use crate::error::Error;

/// Query parameters of a list call, such as `[("status", "delivered"), ("limit", "50")]`.
pub type Query<'a> = &'a [(&'a str, &'a str)];

fn query(params: Query<'_>) -> Vec<(String, String)> {
    params
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Methods every collection shares.
macro_rules! common {
    ($name:ident, $path:expr) => {
        impl<'a> $name<'a> {
            pub(crate) fn new(client: &'a Client) -> Self {
                Self { client }
            }

            /// One page: `{ "object": "list", "data": [...], "has_more": ..., "next_cursor": ... }`.
            pub async fn list(&self, params: Query<'_>) -> Result<Value, Error> {
                self.client
                    .request(Req::get($path).query(query(params)))
                    .await
            }

            /// Every item, fetching the next page when needed.
            pub async fn all(&self, params: Query<'_>) -> Result<Vec<Value>, Error> {
                self.client.paginate($path, params).await
            }

            pub async fn get(&self, id: &str) -> Result<Value, Error> {
                self.client
                    .request(Req::get(format!("{}/{id}", $path)))
                    .await
            }
        }
    };
}

macro_rules! create_update_delete {
    ($name:ident, $path:expr) => {
        impl<'a> $name<'a> {
            pub async fn create<T: Serialize + ?Sized>(&self, params: &T) -> Result<Value, Error> {
                let req = Req::write(Method::POST, $path).json(params)?;
                self.client.request(req).await
            }

            pub async fn update<T: Serialize + ?Sized>(
                &self,
                id: &str,
                params: &T,
            ) -> Result<Value, Error> {
                let req = Req::write(Method::PATCH, format!("{}/{id}", $path)).json(params)?;
                self.client.request(req).await
            }

            pub async fn delete(&self, id: &str) -> Result<(), Error> {
                self.client
                    .request(Req::write(Method::DELETE, format!("{}/{id}", $path)))
                    .await
                    .map(|_| ())
            }
        }
    };
}

async fn post_action(client: &Client, path: String, body: Option<Value>) -> Result<Value, Error> {
    let mut req = Req::write(Method::POST, path);
    if let Some(body) = body {
        req.body = Body::Json(body);
    }
    client.request(req).await
}

fn new_key() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// `client.emails()`.
pub struct Emails<'a> {
    client: &'a Client,
}
common!(Emails, "/emails");

impl Emails<'_> {
    /// Queues one email. An idempotency key is generated, so a retry never sends twice.
    pub async fn send<T: Serialize + ?Sized>(&self, params: &T) -> Result<Value, Error> {
        self.send_with_key(params, &new_key()).await
    }

    /// Like [`send`](Self::send), with your own idempotency key (an order number, for example).
    pub async fn send_with_key<T: Serialize + ?Sized>(
        &self,
        params: &T,
        idempotency_key: &str,
    ) -> Result<Value, Error> {
        let req = Req::write(Method::POST, "/emails")
            .json(params)?
            .key(idempotency_key);
        self.client.request(req).await
    }

    /// Queues up to 100 emails at once. Attachments are not supported in a batch.
    pub async fn batch<T: Serialize>(&self, emails: &[T]) -> Result<Value, Error> {
        self.batch_with_key(emails, &new_key()).await
    }

    pub async fn batch_with_key<T: Serialize>(
        &self,
        emails: &[T],
        idempotency_key: &str,
    ) -> Result<Value, Error> {
        let req = Req::write(Method::POST, "/emails/batch")
            .json(emails)?
            .key(idempotency_key);
        self.client.request(req).await
    }

    /// Moves a scheduled email: `{ "scheduled_at": "2026-12-25T09:00:00Z" }`.
    pub async fn reschedule<T: Serialize + ?Sized>(
        &self,
        id: &str,
        params: &T,
    ) -> Result<Value, Error> {
        let req = Req::write(Method::PATCH, format!("/emails/{id}")).json(params)?;
        self.client.request(req).await
    }

    /// Cancels a scheduled email and refunds its credits.
    pub async fn cancel(&self, id: &str) -> Result<Value, Error> {
        post_action(self.client, format!("/emails/{id}/cancel"), None).await
    }

    pub async fn attachments(&self, id: &str) -> Result<Value, Error> {
        self.client
            .request(Req::get(format!("/emails/{id}/attachments")))
            .await
    }
}

/// `client.domains()`.
pub struct Domains<'a> {
    client: &'a Client,
}
common!(Domains, "/domains");
create_update_delete!(Domains, "/domains");

impl Domains<'_> {
    /// Asks the API to check the DNS records of a domain.
    pub async fn verify(&self, id: &str) -> Result<Value, Error> {
        post_action(self.client, format!("/domains/{id}/verify"), None).await
    }
}

/// `client.templates()`.
pub struct Templates<'a> {
    client: &'a Client,
}
common!(Templates, "/templates");
create_update_delete!(Templates, "/templates");

impl Templates<'_> {
    pub async fn publish(&self, id: &str) -> Result<Value, Error> {
        post_action(self.client, format!("/templates/{id}/publish"), None).await
    }

    /// Renders a template with data: `{ "data": { "name": "Jane" }, "version": 2 }`.
    pub async fn render<T: Serialize + ?Sized>(
        &self,
        id: &str,
        params: &T,
    ) -> Result<Value, Error> {
        let body = serde_json::to_value(params)?;
        post_action(self.client, format!("/templates/{id}/render"), Some(body)).await
    }

    pub async fn versions(&self, id: &str) -> Result<Value, Error> {
        self.client
            .request(Req::get(format!("/templates/{id}/versions")))
            .await
    }
}

/// `client.webhooks()`.
pub struct Webhooks<'a> {
    client: &'a Client,
}
common!(Webhooks, "/webhooks");
create_update_delete!(Webhooks, "/webhooks");

impl Webhooks<'_> {
    pub async fn rotate_secret(&self, id: &str) -> Result<Value, Error> {
        post_action(self.client, format!("/webhooks/{id}/rotate-secret"), None).await
    }

    /// Sends a `webhook.test` event to the endpoint.
    pub async fn test(&self, id: &str) -> Result<Value, Error> {
        post_action(self.client, format!("/webhooks/{id}/test"), None).await
    }
}

/// `client.files()`.
pub struct Files<'a> {
    client: &'a Client,
}
common!(Files, "/files");

impl Files<'_> {
    pub async fn delete(&self, id: &str) -> Result<(), Error> {
        self.client
            .request(Req::write(Method::DELETE, format!("/files/{id}")))
            .await
            .map(|_| ())
    }

    /// Uploads a file (multipart). Reference it later in an email by its `file_...` id.
    pub async fn upload(
        &self,
        content: impl Into<Vec<u8>>,
        filename: &str,
        content_type: &str,
    ) -> Result<Value, Error> {
        let boundary = format!("noburi-{}", uuid::Uuid::new_v4().simple());
        let mut body: Vec<u8> = Vec::new();
        let safe_name = filename.replace('"', "%22").replace(['\r', '\n'], "");
        body.extend(format!("--{boundary}\r\n").as_bytes());
        body.extend(
            format!("Content-Disposition: form-data; name=\"file\"; filename=\"{safe_name}\"\r\n")
                .as_bytes(),
        );
        body.extend(format!("Content-Type: {content_type}\r\n\r\n").as_bytes());
        body.extend(content.into());
        body.extend(b"\r\n");
        body.extend(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"content_type\"\r\n\r\n{content_type}\r\n--{boundary}--\r\n"
            )
            .as_bytes(),
        );

        let mut req = Req::write(Method::POST, "/files");
        req.body = Body::Raw {
            bytes: body,
            content_type: format!("multipart/form-data; boundary={boundary}"),
        };
        self.client.request(req).await
    }
}
