//! Error types for the Anthropic API client.
//!
//! Provides structured error types that distinguish between retryable and
//! non-retryable errors, API errors with status codes, and connection-level
//! failures.

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// ApiError
// ---------------------------------------------------------------------------

/// An error returned by the Anthropic API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    /// The HTTP status code. Defaults to 0 when absent (e.g., in SSE error events).
    #[serde(default)]
    pub status: u16,
    /// The error type string from the API (e.g., "overloaded_error").
    #[serde(rename = "type")]
    pub error_type: String,
    /// A human-readable error message.
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "API error {} ({}): {}",
            self.status, self.error_type, self.message
        )
    }
}

impl std::error::Error for ApiError {}

impl ApiError {
    /// Returns `true` if this error is retryable (e.g., 429, 529, 500, 503).
    pub fn is_retryable(&self) -> bool {
        matches!(self.status, 429 | 500 | 503 | 529)
    }

    /// Returns `true` if this is an overloaded error (529).
    pub fn is_overloaded(&self) -> bool {
        self.status == 529
    }

    /// Returns `true` if this is a rate limit error (429).
    pub fn is_rate_limited(&self) -> bool {
        self.status == 429
    }

    /// Returns `true` if this is an authentication error (401).
    pub fn is_auth_error(&self) -> bool {
        self.status == 401
    }

    /// Returns `true` if this is a context window overflow (400 with specific type).
    pub fn is_context_overflow(&self) -> bool {
        self.status == 400 && self.error_type == "invalid_request_error"
            && self.message.contains("context window")
    }
}

// ---------------------------------------------------------------------------
// ApiErrorKind
// ---------------------------------------------------------------------------

/// Categorized API error kinds for pattern matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiErrorKind {
    /// The server is overloaded (529).
    Overloaded,
    /// Rate limited (429).
    RateLimited,
    /// Authentication failure (401).
    AuthenticationFailed,
    /// The request is invalid (400).
    InvalidRequest,
    /// The context window was exceeded.
    ContextOverflow,
    /// Server error (500, 503).
    ServerError,
    /// An unknown or unclassified error.
    Unknown,
}

impl From<&ApiError> for ApiErrorKind {
    fn from(err: &ApiError) -> Self {
        if err.is_overloaded() {
            ApiErrorKind::Overloaded
        } else if err.is_rate_limited() {
            ApiErrorKind::RateLimited
        } else if err.is_auth_error() {
            ApiErrorKind::AuthenticationFailed
        } else if err.is_context_overflow() {
            ApiErrorKind::ContextOverflow
        } else if err.status == 400 {
            ApiErrorKind::InvalidRequest
        } else if matches!(err.status, 500 | 503) {
            ApiErrorKind::ServerError
        } else {
            ApiErrorKind::Unknown
        }
    }
}

// ---------------------------------------------------------------------------
// ConnectionError
// ---------------------------------------------------------------------------

/// A connection-level error (not an API response).
#[derive(Debug, thiserror::Error)]
pub enum ConnectionError {
    /// An SSL/TLS error occurred.
    #[error("SSL/TLS error: {0}")]
    Ssl(String),

    /// A connection timeout occurred.
    #[error("Connection timeout after {0:?}")]
    Timeout(std::time::Duration),

    /// DNS resolution failed.
    #[error("DNS resolution failed: {0}")]
    DnsFailure(String),

    /// The connection was refused.
    #[error("Connection refused: {0}")]
    ConnectionRefused(String),

    /// A generic network error.
    #[error("Network error: {0}")]
    Network(String),

    /// The SSE stream was unexpectedly closed.
    #[error("Stream closed unexpectedly")]
    StreamClosed,
}

impl ConnectionError {
    /// Classify a `reqwest::Error` into a `ConnectionError`.
    pub fn from_reqwest(err: &reqwest::Error) -> Self {
        if err.is_timeout() {
            ConnectionError::Timeout(std::time::Duration::from_secs(60))
        } else if err.is_connect() {
            ConnectionError::ConnectionRefused(err.to_string())
        } else {
            ConnectionError::Network(err.to_string())
        }
    }

    /// Returns `true` if this connection error is retryable.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            ConnectionError::Timeout(_)
                | ConnectionError::Network(_)
                | ConnectionError::StreamClosed
        )
    }
}

// ---------------------------------------------------------------------------
// Top-level error enum
// ---------------------------------------------------------------------------

/// The top-level error type for the claude-api crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// An API-level error with an HTTP status code.
    #[error("{0}")]
    Api(ApiError),

    /// A connection-level error.
    #[error("Connection error: {0}")]
    Connection(#[from] ConnectionError),

    /// A serialization or deserialization error.
    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// An HTTP client error.
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    /// A stream processing error.
    #[error("Stream error: {0}")]
    Stream(String),

    /// The request was aborted by the caller.
    #[error("Request aborted")]
    Aborted,

    /// A generic error.
    #[error("{0}")]
    Other(#[from] anyhow::Error),
}

impl Error {
    /// Returns `true` if the error is retryable.
    pub fn is_retryable(&self) -> bool {
        match self {
            Error::Api(e) => e.is_retryable(),
            Error::Connection(e) => e.is_retryable(),
            Error::Http(e) => e.is_timeout() || e.is_connect(),
            Error::Stream(_) => true,
            _ => false,
        }
    }
}
