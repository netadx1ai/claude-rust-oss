//! The main Anthropic API client for making Messages API calls.

use serde::Deserialize;

use crate::error::Error;
use crate::request::MessagesRequest;
use crate::streaming::{SseStream, StreamEvent};
use crate::types::Message;

/// Helper envelope for Anthropic API error responses: `{"error":{"type":"...","message":"..."}}`.
#[derive(Deserialize)]
struct ApiErrorEnvelope {
    error: ApiErrorBody,
}

#[derive(Deserialize)]
struct ApiErrorBody {
    #[serde(rename = "type")]
    error_type: String,
    message: String,
}

/// Parse an API error from a response body and HTTP status code.
///
/// Handles both the Anthropic envelope format `{"error":{...}}` and flat formats.
fn parse_api_error(status: u16, body: &str) -> crate::error::ApiError {
    // Try the standard Anthropic envelope first: {"error":{"type":"...","message":"..."}}
    if let Ok(envelope) = serde_json::from_str::<ApiErrorEnvelope>(body) {
        return crate::error::ApiError {
            status,
            error_type: envelope.error.error_type,
            message: envelope.error.message,
        };
    }
    // Fallback: try to parse directly as ApiError.
    if let Ok(mut err) = serde_json::from_str::<crate::error::ApiError>(body) {
        if err.status == 0 {
            err.status = status;
        }
        return err;
    }
    // Last resort: use the raw body as the message.
    crate::error::ApiError {
        status,
        error_type: "unknown".to_string(),
        message: body.to_string(),
    }
}

/// Configuration for the Anthropic API client.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// The API key or OAuth token.
    pub api_key: String,
    /// The base URL for the API (default: <https://api.anthropic.com>).
    pub base_url: String,
    /// The API version header value.
    pub api_version: String,
    /// Optional beta features to enable.
    pub betas: Vec<String>,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            api_key: String::new(),
            base_url: "https://api.anthropic.com".to_string(),
            api_version: "2023-06-01".to_string(),
            betas: Vec::new(),
        }
    }
}

/// The main client for the Anthropic Messages API.
#[derive(Debug, Clone)]
pub struct AnthropicClient {
    config: ClientConfig,
    http: reqwest::Client,
}

impl AnthropicClient {
    /// Create a new client with the given configuration.
    pub fn new(config: ClientConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .expect("failed to build HTTP client");
        Self { config, http }
    }

    /// Create a new client with just an API key, using default settings.
    pub fn with_api_key(api_key: impl Into<String>) -> Self {
        Self::new(ClientConfig {
            api_key: api_key.into(),
            ..Default::default()
        })
    }

    /// Returns the configured base URL.
    pub fn base_url(&self) -> &str {
        &self.config.base_url
    }

    /// Send a messages request and return the full response (non-streaming).
    pub async fn messages(&self, request: &MessagesRequest) -> Result<Message, Error> {
        let url = format!("{}/v1/messages", self.config.base_url);
        let mut req = self
            .http
            .post(&url)
            .header("x-api-key", &self.config.api_key)
            .header("anthropic-version", &self.config.api_version)
            .header("content-type", "application/json");
        // Also send Authorization header for proxies/local APIs that expect it.
        if !self.config.api_key.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.config.api_key));
        }
        let resp = req
            .json(request)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            let api_err = parse_api_error(status, &body);
            return Err(Error::Api(api_err));
        }

        let message: Message = resp.json().await?;
        Ok(message)
    }

    /// Send a messages request and return a streaming SSE response.
    pub async fn messages_stream(
        &self,
        request: &MessagesRequest,
    ) -> Result<SseStream, Error> {
        let url = format!("{}/v1/messages", self.config.base_url);
        let mut req_body = serde_json::to_value(request)
            .map_err(Error::Serialization)?;
        req_body.as_object_mut()
            .expect("request should be an object")
            .insert("stream".to_string(), serde_json::Value::Bool(true));

        let mut req = self
            .http
            .post(&url)
            .header("x-api-key", &self.config.api_key)
            .header("anthropic-version", &self.config.api_version)
            .header("content-type", "application/json");
        if !self.config.api_key.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.config.api_key));
        }
        let resp = req
            .json(&req_body)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            let api_err = parse_api_error(status, &body);
            return Err(Error::Api(api_err));
        }

        Ok(SseStream::from_response(resp))
    }

    /// Send a request and collect all stream events into a final message.
    pub async fn messages_collect(
        &self,
        request: &MessagesRequest,
    ) -> Result<(Message, Vec<StreamEvent>), Error> {
        use futures::StreamExt;
        let mut stream = self.messages_stream(request).await?;
        let mut events = Vec::new();
        let mut accumulator = crate::streaming::ContentBlockAccumulator::new();

        while let Some(event_result) = stream.next().await {
            let event = event_result?;
            accumulator.apply(&event);
            events.push(event);
        }

        let message = accumulator.into_message();
        Ok((message, events))
    }
}
