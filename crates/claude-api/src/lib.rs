//! # claude-api
//!
//! Anthropic Messages API client with SSE streaming support.
//!
//! This crate provides:
//! - **Types** (`types`): Core API types for messages, content blocks, and roles.
//! - **Request building** (`request`): Builder pattern for constructing API requests.
//! - **SSE streaming** (`streaming`): Server-Sent Events stream processing and delta accumulation.
//! - **Client** (`client`): The main `AnthropicClient` for making API calls.
//! - **Retry logic** (`retry`): Exponential backoff, model fallback, and overload handling.
//! - **Usage tracking** (`usage`): Token counting, cost calculation, and usage accumulation.
//! - **Error handling** (`error`): Structured API error types.

pub mod any_client;
pub mod client;
pub mod error;
pub mod openai_client;
pub mod request;
pub mod retry;
pub mod streaming;
pub mod types;
pub mod usage;

#[cfg(test)]
mod tests;

// Re-export key types at crate root for convenience.
pub use any_client::AnyClient;
pub use client::{AnthropicClient, ClientAuthMethod, ClientConfig, Provider};
pub use error::{ApiError, ApiErrorKind, ConnectionError};
pub use openai_client::{OpenAIClient, OpenAIClientConfig};
pub use request::{MessagesRequest, MessagesRequestBuilder, ThinkingConfig, ToolDefinition};
pub use retry::{RetryConfig, RetryWrapper};
pub use streaming::{ContentBlockAccumulator, Delta, SseStream, StreamEvent};
pub use types::{
    CacheControl, ContentBlock, ImageBlock, ImageSource, Message, Role, StopReason, TextBlock,
    ThinkingBlock, ToolResultBlock, ToolResultContent, ToolUseBlock, Usage,
};
pub use usage::{ModelUsageStats, UsageAccumulator};
