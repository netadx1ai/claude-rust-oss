//! Unified client enum that dispatches to either `AnthropicClient` or `OpenAIClient`.

use std::sync::Arc;

use crate::client::AnthropicClient;
use crate::error::Error;
use crate::openai_client::OpenAIClient;
use crate::request::MessagesRequest;
use crate::streaming::SseStream;
use crate::types::Message;

/// Wrapper over all supported LLM API backends.
#[derive(Debug, Clone)]
pub enum AnyClient {
    Anthropic(AnthropicClient),
    OpenAI(OpenAIClient),
}

impl AnyClient {
    /// Send a streaming request.
    pub async fn messages_stream(&self, request: &MessagesRequest) -> Result<SseStream, Error> {
        match self {
            AnyClient::Anthropic(c) => c.messages_stream(request).await,
            AnyClient::OpenAI(c) => c.messages_stream(request).await,
        }
    }

    /// Send a non-streaming request.
    pub async fn messages(&self, request: &MessagesRequest) -> Result<Message, Error> {
        match self {
            AnyClient::Anthropic(c) => c.messages(request).await,
            AnyClient::OpenAI(c) => c.messages(request).await,
        }
    }

    /// Update the auth token at runtime (used by token refresh / OAuth).
    pub fn update_token(&self, new_token: String) {
        match self {
            AnyClient::Anthropic(c) => c.update_token(new_token),
            AnyClient::OpenAI(c) => c.update_token(new_token),
        }
    }

    /// Returns `true` if this is the Anthropic backend.
    pub fn is_anthropic(&self) -> bool {
        matches!(self, AnyClient::Anthropic(_))
    }

    /// Unwrap as `Arc<AnthropicClient>` — panics if this is not the Anthropic variant.
    ///
    /// Used only in code paths that are Anthropic-specific (e.g. `RetryWrapper`
    /// token refresh via `update_token`).
    pub fn as_anthropic_ref(&self) -> Option<&AnthropicClient> {
        match self {
            AnyClient::Anthropic(c) => Some(c),
            _ => None,
        }
    }
}
