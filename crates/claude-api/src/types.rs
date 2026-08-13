//! Core API types for the Anthropic Messages API.
//!
//! These types map directly to the JSON structures sent to and received from
//! the Anthropic Messages API. All types derive `Serialize` and `Deserialize`
//! with appropriate `serde` rename attributes to match the API's snake_case
//! JSON field naming.

use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------------------
// Role
// ---------------------------------------------------------------------------

/// The role of a message participant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// A user message.
    User,
    /// An assistant (model) message.
    Assistant,
}

// ---------------------------------------------------------------------------
// Message
// ---------------------------------------------------------------------------

/// A single message in a conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    /// The role of the message author.
    pub role: Role,
    /// The content blocks that make up this message.
    pub content: Vec<ContentBlock>,
    /// The model that generated this message (present in responses).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The reason the model stopped generating.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<StopReason>,
    /// A unique identifier for this message (present in responses).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Token usage information (present in responses).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

impl Message {
    /// Create a new user message with a single text content block.
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: Role::User,
            content: vec![ContentBlock::Text(TextBlock {
                text: text.into(),
                cache_control: None,
                citations: Vec::new(),
            })],
            model: None,
            stop_reason: None,
            id: None,
            usage: None,
        }
    }

    /// Create a new assistant message with a single text content block.
    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: Role::Assistant,
            content: vec![ContentBlock::Text(TextBlock {
                text: text.into(),
                cache_control: None,
                citations: Vec::new(),
            })],
            model: None,
            stop_reason: None,
            id: None,
            usage: None,
        }
    }

    /// Extract all text content from this message, concatenated.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text(t) => Some(t.text.as_str()),
                _ => None,
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// ContentBlock
// ---------------------------------------------------------------------------

/// A content block within a message.
///
/// Messages are composed of one or more content blocks, each of a specific
/// type. The API uses a `type` field to discriminate between block types.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    /// A text content block.
    Text(TextBlock),
    /// An image content block.
    Image(ImageBlock),
    /// A tool use request from the model.
    #[serde(rename = "tool_use")]
    ToolUse(ToolUseBlock),
    /// A tool result returned to the model.
    #[serde(rename = "tool_result")]
    ToolResult(ToolResultBlock),
    /// An extended thinking block.
    Thinking(ThinkingBlock),
    /// A server-side tool use block (e.g., web search).
    #[serde(rename = "server_tool_use")]
    ServerToolUse(ServerToolUseBlock),
    /// A server-side tool result block.
    #[serde(rename = "server_tool_result")]
    ServerToolResult(ServerToolResultBlock),
}

// ---------------------------------------------------------------------------
// TextBlock
// ---------------------------------------------------------------------------

/// A block of text content.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextBlock {
    /// The text content.
    pub text: String,
    /// Optional cache control directive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
    /// Citations accumulated from `citations_delta` SSE events, if any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citations: Vec<serde_json::Value>,
}

// ---------------------------------------------------------------------------
// ImageBlock
// ---------------------------------------------------------------------------

/// An image content block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageBlock {
    /// The image source data.
    pub source: ImageSource,
}

/// The source of an image, either base64-encoded or a URL.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ImageSource {
    /// Base64-encoded image data.
    Base64 {
        /// The media type (e.g., "image/png").
        media_type: String,
        /// The base64-encoded image data.
        data: String,
    },
    /// A URL pointing to an image.
    Url {
        /// The image URL.
        url: String,
    },
}

// ---------------------------------------------------------------------------
// ToolUseBlock
// ---------------------------------------------------------------------------

/// A tool use request from the model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolUseBlock {
    /// A unique identifier for this tool use.
    pub id: String,
    /// The name of the tool to invoke.
    pub name: String,
    /// The JSON input to pass to the tool.
    pub input: Value,
    /// Optional cache control directive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
}

// ---------------------------------------------------------------------------
// ToolResultBlock
// ---------------------------------------------------------------------------

/// A tool result returned to the model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResultBlock {
    /// The ID of the tool use this result corresponds to.
    pub tool_use_id: String,
    /// The content of the tool result.
    pub content: ToolResultContent,
    /// Whether the tool execution resulted in an error.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_error: bool,
    /// Optional cache control directive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
    /// True when output was clipped to the byte cap (partial content).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub result_was_truncated: bool,
}

/// The content payload of a tool result.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToolResultContent {
    /// A simple text result.
    Text(String),
    /// A structured result with multiple content blocks.
    Blocks(Vec<ContentBlock>),
}

// ---------------------------------------------------------------------------
// ThinkingBlock
// ---------------------------------------------------------------------------

/// An extended thinking block produced by the model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThinkingBlock {
    /// The thinking text content.
    pub thinking: String,
    /// A cryptographic signature for the thinking block (absent on non-Anthropic models).
    #[serde(default)]
    pub signature: String,
}

// ---------------------------------------------------------------------------
// ServerToolUseBlock / ServerToolResultBlock
// ---------------------------------------------------------------------------

/// A server-side tool use block (e.g., built-in web search).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerToolUseBlock {
    /// A unique identifier for this tool use.
    pub id: String,
    /// The name of the server tool.
    pub name: String,
    /// The input provided to the server tool.
    pub input: Value,
}

/// A server-side tool result block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerToolResultBlock {
    /// The ID of the tool use this result corresponds to.
    pub tool_use_id: String,
    /// The result content.
    pub content: Value,
}

// ---------------------------------------------------------------------------
// StopReason
// ---------------------------------------------------------------------------

/// The reason the model stopped generating content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// The model reached a natural stopping point.
    EndTurn,
    /// The model hit the max_tokens limit.
    MaxTokens,
    /// The model emitted a stop sequence.
    StopSequence,
    /// The model wants to use a tool.
    ToolUse,
    /// The context window was exceeded (server-side truncation).
    ContextWindowExceeded,
}

// ---------------------------------------------------------------------------
// Usage
// ---------------------------------------------------------------------------

/// Token usage information returned by the API.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    /// Number of input tokens consumed.
    #[serde(default)]
    pub input_tokens: u64,
    /// Number of output tokens generated.
    #[serde(default)]
    pub output_tokens: u64,
    /// Number of input tokens read from cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_read_input_tokens: Option<u64>,
    /// Number of tokens written to cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_creation_input_tokens: Option<u64>,
    /// Whether a server tool was used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_tool_use: Option<ServerToolUseInfo>,
    /// The service tier used for this request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
}

/// Information about server tool usage in the response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerToolUseInfo {
    /// The name of the server tool used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web_search_requests: Option<u64>,
}

// ---------------------------------------------------------------------------
// CacheControl
// ---------------------------------------------------------------------------

/// Cache control directive for prompt caching.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheControl {
    /// The cache control type (typically "ephemeral").
    #[serde(rename = "type")]
    pub type_: String,
    /// Optional TTL for the cache entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttl: Option<String>,
    /// Optional scope for the cache entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

impl CacheControl {
    /// Create an ephemeral cache control directive.
    pub fn ephemeral() -> Self {
        Self {
            type_: "ephemeral".to_string(),
            ttl: None,
            scope: None,
        }
    }
}
