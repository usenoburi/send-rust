use std::time::Duration;

/// What went wrong, as far as the API says. Match on it instead of on status codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// 401: the key is missing, wrong or revoked.
    Authentication,
    /// 402: not enough credits.
    InsufficientCredits,
    /// 403: the key may not do this.
    Permission,
    /// 404.
    NotFound,
    /// 409: the idempotency key was reused with another request.
    Idempotency,
    /// 422: a field is missing or invalid, see [`ApiError::param`].
    Validation,
    /// 429.
    RateLimit,
    /// Any other status.
    Other,
}

impl ErrorKind {
    pub(crate) fn from_status(status: u16) -> Self {
        match status {
            401 => Self::Authentication,
            402 => Self::InsufficientCredits,
            403 => Self::Permission,
            404 => Self::NotFound,
            409 => Self::Idempotency,
            422 => Self::Validation,
            429 => Self::RateLimit,
            _ => Self::Other,
        }
    }
}

/// An error answered by the API.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{message} ({code}, HTTP {status})")]
pub struct ApiError {
    pub kind: ErrorKind,
    /// HTTP status.
    pub status: u16,
    /// API error type, such as `validation_error`.
    pub error_type: String,
    /// Machine readable code, such as `invalid_param`.
    pub code: String,
    pub message: String,
    /// The request field at fault, when there is one.
    pub param: Option<String>,
    pub doc_url: Option<String>,
    /// The `X-Request-Id` header: quote it to support.
    pub request_id: Option<String>,
    /// How long the API asked to wait, on a 429.
    pub retry_after: Option<Duration>,
}

/// Every error this crate returns.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The API answered with an error.
    #[error(transparent)]
    Api(Box<ApiError>),
    /// The API could not be reached: network failure or timeout.
    #[error("noburi send: {0}")]
    Connection(String),
    /// The client is misconfigured (no API key, bad base URL).
    #[error("noburi send: {0}")]
    Config(String),
    /// A request could not be encoded or a response could not be decoded.
    #[error("noburi send: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<ApiError> for Error {
    fn from(error: ApiError) -> Self {
        Self::Api(Box::new(error))
    }
}

impl Error {
    /// The API error, when the API answered with one.
    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Self::Api(e) => Some(e),
            _ => None,
        }
    }

    /// The kind of API error, when the API answered with one.
    pub fn kind(&self) -> Option<ErrorKind> {
        self.api().map(|e| e.kind)
    }
}

/// A webhook signature did not match, was malformed or was too old.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("webhook signature: {0}")]
pub struct SignatureError(pub(crate) &'static str);
