//! The main Anthropic API client for making Messages API calls.

use serde::Deserialize;

use uuid::Uuid;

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

/// The authentication method used by the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClientAuthMethod {
    /// Direct API key — sent as `x-api-key` header.
    #[default]
    ApiKey,
    /// OAuth / session token — sent as `Authorization: Bearer <token>` header.
    Bearer,
}

/// The API provider for Claude models.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Provider {
    /// Anthropic API (default) — api.anthropic.com
    #[default]
    Anthropic,
    /// AWS Bedrock — bedrock-runtime.{region}.amazonaws.com
    Bedrock {
        /// AWS region (e.g., "us-east-1", "us-west-2")
        region: String,
    },
    /// Google Vertex AI — {region}-aiplatform.googleapis.com
    Vertex {
        /// GCP project ID
        project_id: String,
        /// GCP region (e.g., "us-central1", "europe-west1")
        location: String,
    },
}

impl Provider {
    /// Get the base URL for this provider.
    pub fn base_url(&self) -> String {
        match self {
            Provider::Anthropic => "https://api.anthropic.com".to_string(),
            Provider::Bedrock { region } => {
                format!("https://bedrock-runtime.{region}.amazonaws.com")
            }
            Provider::Vertex { project_id, location } => {
                format!("https://{location}-aiplatform.googleapis.com/v1/projects/{project_id}/locations/{location}")
            }
        }
    }

    /// Get the model path prefix for this provider.
    pub fn model_prefix(&self) -> &'static str {
        match self {
            Provider::Anthropic => "",
            Provider::Bedrock { .. } => "bedrock/inference-profile/",
            Provider::Vertex { .. } => "publishers/google/models",
        }
    }
}

/// Configuration for the Anthropic API client.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// The API key or OAuth token value (raw, without "Bearer " prefix).
    pub api_key: String,
    /// How to send the credential in HTTP headers.
    pub auth_method: ClientAuthMethod,
    /// The API provider (Anthropic, Bedrock, or Vertex).
    pub provider: Provider,
    /// The base URL for the API (default: depends on provider).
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
            auth_method: ClientAuthMethod::default(),
            provider: Provider::default(),
            base_url: Provider::default().base_url(),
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
    /// Dynamic token override — when set, takes precedence over `config.api_key`.
    /// Used by [`TokenManager`] to swap in refreshed OAuth tokens at runtime.
    token_override: std::sync::Arc<std::sync::RwLock<Option<String>>>,
}

impl AnthropicClient {
    /// Create a new client with the given configuration.
    pub fn new(config: ClientConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .expect("failed to build HTTP client");
        Self {
            config,
            http,
            token_override: std::sync::Arc::new(std::sync::RwLock::new(None)),
        }
    }

    /// Update the access token at runtime (called after a token refresh).
    pub fn update_token(&self, new_token: String) {
        if let Ok(mut guard) = self.token_override.write() {
            *guard = Some(new_token);
        }
    }

    /// Get the current effective token (override or config).
    fn effective_token(&self) -> String {
        if let Ok(guard) = self.token_override.read() {
            if let Some(ref tok) = *guard {
                return tok.clone();
            }
        }
        self.config.api_key.clone()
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

    /// Apply authentication headers based on the configured auth method.
    fn apply_auth(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let token = self.effective_token();
        match self.config.auth_method {
            ClientAuthMethod::ApiKey => {
                let is_anthropic = self.config.base_url.contains("api.anthropic.com");
                let mut r = if is_anthropic {
                    // Anthropic native: use x-api-key header
                    req.header("x-api-key", &token)
                } else {
                    // Third-party Anthropic-compatible (DashScope, etc.): use Bearer
                    req.header("authorization", format!("Bearer {}", &token))
                };
                // Also send both for maximum compatibility
                if !token.is_empty() && is_anthropic {
                    r = r.header("authorization", format!("Bearer {}", token));
                } else if !token.is_empty() && !is_anthropic {
                    r = r.header("x-api-key", &token);
                }
                // Always send beta flags (required by DashScope and other proxies)
                let betas = if self.config.betas.is_empty() {
                    "claude-code-20250219,oauth-2025-04-20,interleaved-thinking-2025-05-14,fine-grained-tool-streaming-2025-05-14".to_string()
                } else {
                    self.config.betas.join(",")
                };
                r = r.header("anthropic-beta", betas)
                    .header("anthropic-dangerous-direct-browser-access", "true")
                    .header("user-agent", "claude-cli/2.1.75 (external, cli)")
                    .header("x-app", "cli");
                r
            }
            ClientAuthMethod::Bearer => {
                req.header("authorization", format!("Bearer {}", token))
                    // Required beta flags for OAuth token authentication
                    // (matches CLIProxyAPI's applyClaudeHeaders).
                    .header(
                        "anthropic-beta",
                        "claude-code-20250219,oauth-2025-04-20,interleaved-thinking-2025-05-14,fine-grained-tool-streaming-2025-05-14",
                    )
                    .header("anthropic-dangerous-direct-browser-access", "true")
                    .header("x-app", "cli")
                    .header("user-agent", "claude-cli/2.1.75 (external, cli)")
                    .header("x-stainless-package-version", "0.74.0")
                    .header("x-stainless-runtime", "node")
                    .header("x-stainless-lang", "js")
                    .header("x-stainless-arch", "arm64")
                    .header("x-stainless-os", "MacOS")
                    .header("x-stainless-retry-count", "0")
                    .header("x-stainless-timeout", "600")
            }
        }
    }

    /// Build the messages endpoint URL, always appending `?beta=true`
    /// (required by DashScope and other Anthropic-compatible proxies).
    fn messages_url(&self) -> String {
        let base = format!("{}/v1/messages", self.config.base_url);
        format!("{base}?beta=true")
    }

    /// Send a messages request and return the full response (non-streaming).
    pub async fn messages(&self, request: &MessagesRequest) -> Result<Message, Error> {
        let url = self.messages_url();
        let req = self
            .http
            .post(&url)
            .header("anthropic-version", &self.config.api_version)
            .header("content-type", "application/json")
            .header("x-request-id", Uuid::new_v4().to_string());
        let req = self.apply_auth(req);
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

    /// For OAuth Bearer tokens, prepare the request body to match what
    /// Claude Code / CLIProxyAPI sends (thinking injection, system prompt,
    /// max_tokens constraints).
    fn prepare_oauth_body(&self, body: &mut serde_json::Value) {
        if self.config.auth_method != ClientAuthMethod::Bearer {
            return;
        }

        let obj = match body.as_object_mut() {
            Some(o) => o,
            None => return,
        };

        // Inject Claude Code system prompt prefix (required by the API for OAuth tokens).
        // CLIProxyAPI's checkSystemInstructions() does the same.
        const CC_SYSTEM: &str = "You are Claude Code, Anthropic's official CLI for Claude.";
        let system_block = serde_json::json!([{"type": "text", "text": CC_SYSTEM}]);
        match obj.get("system") {
            None => {
                obj.insert("system".to_string(), system_block);
            }
            Some(s) if s.is_string() => {
                let user_system = s.as_str().unwrap_or("").to_string();
                obj.insert(
                    "system".to_string(),
                    serde_json::json!([
                        {"type": "text", "text": CC_SYSTEM},
                        {"type": "text", "text": user_system}
                    ]),
                );
            }
            Some(s) if s.is_array() => {
                let arr = s.as_array().unwrap();
                let first_text = arr.first()
                    .and_then(|b| b.get("text"))
                    .and_then(|t| t.as_str())
                    .unwrap_or("");
                if first_text != CC_SYSTEM {
                    let mut new_arr = vec![serde_json::json!({"type": "text", "text": CC_SYSTEM})];
                    new_arr.extend(arr.iter().cloned());
                    obj.insert("system".to_string(), serde_json::Value::Array(new_arr));
                }
            }
            _ => {}
        }

        // Inject thinking config if not already present.
        if !obj.contains_key("thinking") {
            obj.insert(
                "thinking".to_string(),
                serde_json::json!({
                    "type": "enabled",
                    "budget_tokens": 10000
                }),
            );
        }

        // Ensure max_tokens > thinking.budget_tokens.
        if let Some(thinking) = obj.get("thinking").cloned() {
            if thinking.get("type").and_then(|v| v.as_str()) == Some("enabled") {
                let budget = thinking
                    .get("budget_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let max_tokens = obj
                    .get("max_tokens")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if max_tokens <= budget {
                    obj.insert(
                        "max_tokens".to_string(),
                        serde_json::Value::Number((budget + 4000).into()),
                    );
                }
            }
        }

        // Inject metadata.user_id if not present.
        if !obj.contains_key("metadata") {
            obj.insert(
                "metadata".to_string(),
                serde_json::json!({ "user_id": "clauderust" }),
            );
        }
    }

    /// Send a messages request and return a streaming SSE response.
    pub async fn messages_stream(
        &self,
        request: &MessagesRequest,
    ) -> Result<SseStream, Error> {
        let url = self.messages_url();
        let mut req_body = serde_json::to_value(request)
            .map_err(Error::Serialization)?;
        req_body.as_object_mut()
            .expect("request should be an object")
            .insert("stream".to_string(), serde_json::Value::Bool(true));

        // For OAuth, inject thinking config and ensure constraints.
        self.prepare_oauth_body(&mut req_body);

        let req = self
            .http
            .post(&url)
            .header("anthropic-version", &self.config.api_version)
            .header("content-type", "application/json")
            .header("x-request-id", Uuid::new_v4().to_string());
        let req = self.apply_auth(req);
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

    /// Send a streaming request, falling back to non-streaming on stream errors.
    ///
    /// If the streaming connection fails (e.g. SSE transport error, not an API
    /// error like 429/500), retries with a non-streaming request and converts
    /// the result into a single-event stream.
    pub async fn messages_stream_with_fallback(
        &self,
        request: &MessagesRequest,
    ) -> Result<(Message, Vec<StreamEvent>), Error> {
        match self.messages_stream(request).await {
            Ok(stream) => {
                // Collect the stream normally.
                use futures::StreamExt;
                let mut events = Vec::new();
                let mut accumulator = crate::streaming::ContentBlockAccumulator::new();
                let mut stream = stream;
                while let Some(event_result) = stream.next().await {
                    match event_result {
                        Ok(event) => {
                            accumulator.apply(&event);
                            events.push(event);
                        }
                        Err(e) if Self::is_streaming_transport_error(&e) => {
                            tracing::warn!("stream error mid-flight, falling back to non-streaming: {e}");
                            let message = self.messages(request).await?;
                            return Ok((message, Vec::new()));
                        }
                        Err(e) => return Err(e),
                    }
                }
                let message = accumulator.into_message();
                Ok((message, events))
            }
            Err(e) if Self::is_streaming_transport_error(&e) => {
                tracing::warn!("streaming request failed, falling back to non-streaming: {e}");
                let message = self.messages(request).await?;
                Ok((message, Vec::new()))
            }
            Err(e) => Err(e),
        }
    }

    /// Returns true if this is a transport/connection-level error (not an API error).
    fn is_streaming_transport_error(e: &Error) -> bool {
        matches!(e, Error::Http(_) | Error::Stream(_) | Error::Connection(_))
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

    /// Count tokens for a messages request without executing it.
    ///
    /// Calls the Anthropic token counting endpoint `/v1/messages/count_tokens`.
    /// Returns the total input token count.
    pub async fn count_tokens(&self, request: &MessagesRequest) -> Result<u64, Error> {
        let url = format!("{}/v1/messages/count_tokens", self.config.base_url);
        let req = self
            .http
            .post(&url)
            .header("anthropic-version", &self.config.api_version)
            .header("content-type", "application/json")
            .header("x-request-id", Uuid::new_v4().to_string());
        let req = self.apply_auth(req);
        let resp = req.json(request).send().await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            let api_err = parse_api_error(status, &body);
            return Err(Error::Api(api_err));
        }

        let body: serde_json::Value = resp.json().await?;
        let count = body
            .get("input_tokens")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        Ok(count)
    }
}
