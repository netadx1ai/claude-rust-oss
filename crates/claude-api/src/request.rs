//! Request building for the Anthropic Messages API.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::types::ContentBlock;

/// A complete Messages API request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessagesRequest {
    /// The model to use.
    pub model: String,
    /// The conversation messages.
    pub messages: Vec<MessageParam>,
    /// Maximum tokens to generate.
    pub max_tokens: u64,
    /// Optional system prompt (string or structured blocks).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<SystemPrompt>,
    /// Tool definitions available to the model.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub tools: Vec<ToolDefinition>,
    /// Temperature setting (0.0 to 1.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,
    /// Top-p setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f64>,
    /// Stop sequences.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub stop_sequences: Vec<String>,
    /// Extended thinking configuration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<ThinkingConfig>,
    /// Metadata for the request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<RequestMetadata>,
}

/// A message parameter in a request (simplified from full Message).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageParam {
    /// The role of the message author.
    pub role: String,
    /// The content blocks.
    pub content: Vec<ContentBlock>,
}

/// System prompt configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SystemPrompt {
    /// A simple text system prompt.
    Text(String),
    /// Structured system prompt blocks with cache control.
    Blocks(Vec<SystemBlock>),
}

/// A single block within a structured system prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemBlock {
    /// The type of block (always "text" for now).
    #[serde(rename = "type")]
    pub type_: String,
    /// The text content.
    pub text: String,
    /// Optional cache control.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<crate::types::CacheControl>,
}

/// A tool definition for the API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDefinition {
    /// The tool name.
    pub name: String,
    /// A description of what the tool does.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The JSON schema for the tool's input parameters.
    pub input_schema: Value,
    /// Optional cache control.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<crate::types::CacheControl>,
}

/// Extended thinking configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThinkingConfig {
    /// The type of thinking (always "enabled" when present).
    #[serde(rename = "type")]
    pub type_: String,
    /// The budget for thinking tokens.
    pub budget_tokens: u64,
}

impl ThinkingConfig {
    /// Create an enabled thinking config with the given budget.
    pub fn enabled(budget_tokens: u64) -> Self {
        Self {
            type_: "enabled".to_string(),
            budget_tokens,
        }
    }
}

/// Request metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestMetadata {
    /// A user identifier for abuse detection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
}

/// Builder for constructing a `MessagesRequest`.
#[derive(Debug, Clone)]
pub struct MessagesRequestBuilder {
    model: String,
    messages: Vec<MessageParam>,
    max_tokens: u64,
    system: Option<SystemPrompt>,
    tools: Vec<ToolDefinition>,
    temperature: Option<f64>,
    top_p: Option<f64>,
    stop_sequences: Vec<String>,
    thinking: Option<ThinkingConfig>,
    metadata: Option<RequestMetadata>,
}

impl MessagesRequestBuilder {
    /// Create a new builder with the required fields.
    pub fn new(model: impl Into<String>, max_tokens: u64) -> Self {
        Self {
            model: model.into(),
            messages: Vec::new(),
            max_tokens,
            system: None,
            tools: Vec::new(),
            temperature: None,
            top_p: None,
            stop_sequences: Vec::new(),
            thinking: None,
            metadata: None,
        }
    }

    /// Add a message parameter.
    pub fn message(mut self, msg: MessageParam) -> Self {
        self.messages.push(msg);
        self
    }

    /// Set all messages at once.
    pub fn messages(mut self, msgs: Vec<MessageParam>) -> Self {
        self.messages = msgs;
        self
    }

    /// Set the system prompt.
    pub fn system(mut self, system: SystemPrompt) -> Self {
        self.system = Some(system);
        self
    }

    /// Add a tool definition.
    pub fn tool(mut self, tool: ToolDefinition) -> Self {
        self.tools.push(tool);
        self
    }

    /// Set all tools at once.
    pub fn tools(mut self, tools: Vec<ToolDefinition>) -> Self {
        self.tools = tools;
        self
    }

    /// Set the temperature.
    pub fn temperature(mut self, temp: f64) -> Self {
        self.temperature = Some(temp);
        self
    }

    /// Enable extended thinking.
    pub fn thinking(mut self, config: ThinkingConfig) -> Self {
        self.thinking = Some(config);
        self
    }

    /// Build the request.
    pub fn build(self) -> MessagesRequest {
        MessagesRequest {
            model: self.model,
            messages: self.messages,
            max_tokens: self.max_tokens,
            system: self.system,
            tools: self.tools,
            temperature: self.temperature,
            top_p: self.top_p,
            stop_sequences: self.stop_sequences,
            thinking: self.thinking,
            metadata: self.metadata,
        }
    }
}
