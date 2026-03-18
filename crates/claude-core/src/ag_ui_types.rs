use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// All events emitted over the AG-UI SSE stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RunEvent {
    RunStarted      { thread_id: String, run_id: String },
    RunFinished     { thread_id: String, run_id: String },
    RunError        { message: String, code: Option<String> },
    TextMessageStart { message_id: String, role: MessageRole },
    TextMessageChunk { message_id: String, delta: String },
    TextMessageEnd   { message_id: String },
    ToolCallStart {
        tool_call_id: String,
        tool_call_name: String,
        parent_message_id: String,
    },
    ToolCallChunk { tool_call_id: String, delta: String },
    ToolCallEnd {
        tool_call_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        result: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        is_error: Option<bool>,
    },
    StepStarted   { step_name: String },
    StepFinished  { step_name: String },
    StateSnapshot { snapshot: Value },
    Custom        { name: String, value: Value },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole { User, Assistant }

/// POST /ag-ui/run request body
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRequest {
    pub thread_id: String,
    pub run_id: Option<String>,
    pub messages: Vec<AgUiMessage>,
    pub state: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgUiMessage {
    pub id: String,
    pub role: MessageRole,
    pub content: String,
}

/// POST /ag-ui/session/:id/input
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputRequest {
    pub text: String,
}

/// POST /ag-ui/session/:id/perm
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermRequest {
    pub approved: bool,
    pub tool_call_id: String,
}

/// GET /ag-ui/sessions item
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub thread_id: String,
    pub run_id: String,
    pub state: String,  // "running" | "idle" | "waiting_permission"
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// GET /ag-ui/info response
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfoResponse {
    pub name: String,
    pub version: String,
    pub sessions_count: usize,
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capabilities {
    pub streaming: bool,
    pub multi_session: bool,
}
