//! ACP (Agent Client Protocol) types and bridge functions.
//!
//! Re-exports schema types from the `agent-client-protocol-schema` crate and
//! provides bridge functions for mapping internal types to ACP wire format.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent_loop::ExitReason;
use crate::events::AgentEvent;

// ── Re-exports from ACP schema crate ─────────────────────────────────────────

pub use agent_client_protocol_schema::{
    // Initialization
    InitializeRequest, InitializeResponse,
    AgentCapabilities, SessionCapabilities, SessionListCapabilities,
    PromptCapabilities, McpCapabilities,
    Implementation,
    ProtocolVersion,
    // Authentication
    AuthMethod, AuthMethodAgent, AuthMethodId,
    AuthenticateRequest, AuthenticateResponse,
    // Session lifecycle
    SessionId,
    NewSessionRequest, NewSessionResponse,
    LoadSessionRequest, LoadSessionResponse,
    ListSessionsRequest, ListSessionsResponse,
    SessionInfo,
    // Prompt
    PromptRequest, PromptResponse,
    StopReason,
    // Session updates (streaming)
    SessionNotification, SessionUpdate,
    ContentChunk, ContentBlock, TextContent,
    // Session modes
    SessionMode, SessionModeId, SessionModeState,
    SetSessionModeRequest, SetSessionModeResponse,
    CurrentModeUpdate,
    // Session config
    SessionConfigOption, SessionConfigId, SessionConfigValueId,
    SetSessionConfigOptionRequest, SetSessionConfigOptionResponse,
    ConfigOptionUpdate,
    // Session info
    SessionInfoUpdate,
    // Tool call types
    ToolCall, ToolCallUpdate, ToolCallUpdateFields,
    ToolKind, ToolCallStatus, ToolCallContent, ToolCallId,
    ToolCallLocation, Diff,
    // Cancel
    CancelNotification,
    // Client capabilities
    ClientCapabilities,
};

// ── JSON-RPC error codes ─────────────────────────────────────────────────────

pub const ERR_PARSE: i32 = -32700;
pub const ERR_METHOD: i32 = -32601;
pub const ERR_PARAMS: i32 = -32602;
pub const ERR_AUTH_REQUIRED: i32 = -32000;
pub const ERR_NOT_FOUND: i32 = -32002;
pub const ERR_NOT_INITIALIZED: i32 = -32003;

// ── JSON-RPC wire types (Send-safe, our own) ──────────────────────────────────

/// A JSON-RPC 2.0 request.
#[derive(Debug, Clone, Deserialize)]
pub struct AcpJsonRpcRequest {
    pub jsonrpc: Option<String>,
    pub id: Option<Value>,
    pub method: String,
    pub params: Option<Value>,
}

/// A JSON-RPC 2.0 error object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcpJsonRpcError {
    pub code: i32,
    pub message: String,
}

impl AcpJsonRpcError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// A JSON-RPC 2.0 response.
#[derive(Debug, Clone, Serialize)]
pub struct AcpJsonRpcResponse<T: Serialize> {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<AcpJsonRpcError>,
}

impl<T: Serialize> AcpJsonRpcResponse<T> {
    pub fn ok(id: Option<Value>, result: T) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Option<Value>, error: AcpJsonRpcError) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// A JSON-RPC 2.0 notification (no id, no response expected).
#[derive(Debug, Clone, Serialize)]
pub struct AcpJsonRpcNotification<T: Serialize> {
    pub jsonrpc: String,
    pub method: String,
    pub params: T,
}

impl<T: Serialize> AcpJsonRpcNotification<T> {
    pub fn new(method: impl Into<String>, params: T) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            method: method.into(),
            params,
        }
    }
}

// ── Bridge functions ──────────────────────────────────────────────────────────

/// Map our tool names to ACP ToolKind.
pub fn tool_name_to_kind(name: &str) -> ToolKind {
    match name {
        "Read" | "Glob" | "Grep" | "ReadImage" => ToolKind::Read,
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ToolKind::Edit,
        "Bash" | "BashBackground" => ToolKind::Execute,
        "Search" | "WebSearch" | "ToolSearch" => ToolKind::Search,
        "Think" => ToolKind::Think,
        "WebFetch" | "Fetch" => ToolKind::Fetch,
        _ => ToolKind::Other,
    }
}

/// Map our ExitReason to ACP StopReason.
pub fn exit_reason_to_stop_reason(reason: &ExitReason) -> StopReason {
    match reason {
        ExitReason::Completed => StopReason::EndTurn,
        ExitReason::MaxTurns => StopReason::MaxTurnRequests,
        ExitReason::BlockingLimit => StopReason::MaxTokens,
        ExitReason::AbortedStreaming | ExitReason::AbortedTools => StopReason::Cancelled,
        ExitReason::StopHookPrevented | ExitReason::HookStopped(_) => StopReason::Refusal,
        ExitReason::ModelError(_) => StopReason::EndTurn,
        ExitReason::ImageError(_) => StopReason::EndTurn,
        ExitReason::PromptTooLong => StopReason::MaxTokens,
    }
}

/// Map an AgentEvent to an ACP SessionUpdate.
/// Returns None for events that have no ACP equivalent.
pub fn agent_event_to_session_update(event: &AgentEvent) -> Option<SessionUpdate> {
    match event {
        AgentEvent::StreamingText { text } => {
            Some(SessionUpdate::AgentMessageChunk(
                ContentChunk::new(ContentBlock::Text(TextContent::new(text.clone())))
            ))
        }
        AgentEvent::StreamingThinking { thinking } => {
            Some(SessionUpdate::AgentThoughtChunk(
                ContentChunk::new(ContentBlock::Text(TextContent::new(thinking.clone())))
            ))
        }
        AgentEvent::ToolUseStarted { id, name, input } => {
            Some(SessionUpdate::ToolCall(
                ToolCall::new(ToolCallId::new(id.to_string()), format!("Running: {}", name))
                    .kind(tool_name_to_kind(name))
                    .status(ToolCallStatus::InProgress)
                    .raw_input(input.clone())
            ))
        }
        AgentEvent::ToolUseCompleted { id, name, result } => {
            // Extract text from tool result for display.
            let output_text = match &result.content {
                claude_api::types::ToolResultContent::Text(t) => t.clone(),
                claude_api::types::ToolResultContent::Blocks(blocks) => {
                    blocks.iter()
                        .filter_map(|b| {
                            if let claude_api::types::ContentBlock::Text(t) = b {
                                Some(t.text.as_str())
                            } else {
                                None
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                }
            };

            let mut fields = ToolCallUpdateFields::new()
                .status(ToolCallStatus::Completed)
                .title(format!("Completed: {}", name));

            if !output_text.is_empty() {
                fields = fields.raw_output(serde_json::Value::String(output_text));
            }

            Some(SessionUpdate::ToolCallUpdate(
                ToolCallUpdate::new(ToolCallId::new(id.to_string()), fields)
            ))
        }
        AgentEvent::Error { message } => {
            Some(SessionUpdate::AgentMessageChunk(
                ContentChunk::new(ContentBlock::Text(TextContent::new(
                    format!("Error: {}", message)
                )))
            ))
        }
        // Events with no direct ACP mapping
        AgentEvent::TurnStarted { .. }
        | AgentEvent::TurnCompleted { .. }
        | AgentEvent::ToolUsePermissionNeeded { .. }
        | AgentEvent::UserQuestionNeeded { .. }
        | AgentEvent::Compacting
        | AgentEvent::CompactionDone
        | AgentEvent::UsageUpdate { .. }
        | AgentEvent::Completed { .. } => None,
    }
}

/// Helper to deserialize JSON-RPC params into a typed struct.
pub fn parse_params<T: serde::de::DeserializeOwned>(params: Option<Value>) -> Result<T, AcpJsonRpcError> {
    let val = params.unwrap_or(Value::Object(serde_json::Map::new()));
    serde_json::from_value(val).map_err(|e| {
        AcpJsonRpcError::new(ERR_PARAMS, format!("Invalid params: {}", e))
    })
}
