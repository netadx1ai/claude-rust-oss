//! # claude-mcp
//!
//! MCP (Model Context Protocol) client implementation for Claude Code.
//!
//! This crate provides:
//! - MCP server configuration loading (`config`)
//! - Transport implementations: stdio and SSE (`transport`)
//! - Per-server MCP client (`client`)
//! - Tool naming conventions (`naming`)
//! - Protocol type definitions (`types`)
//! - Multi-server connection manager (`manager`)

pub mod channels;
pub mod client;
pub mod config;
pub mod manager;
pub mod naming;
pub mod transport;
pub mod types;

// Re-export key types at crate root.
pub use client::McpClient;
pub use config::McpServerConfig;
pub use manager::{McpManager, McpPromptWithServer, McpToolWithServer};
pub use naming::{mcp_tool_name, parse_mcp_tool_name};
pub use transport::{
    HttpTransport, McpTransport, SdkTransport, SseIdeTransport, SseTransport, StdioTransport,
    WebSocketTransport, WsIdeTransport,
};
pub use types::{
    JsonRpcError, JsonRpcId, JsonRpcNotification, JsonRpcRequest, JsonRpcResponse,
    McpPromptDefinition, McpPromptMessage, McpResource, McpResourceContent, McpToolDefinition,
};
