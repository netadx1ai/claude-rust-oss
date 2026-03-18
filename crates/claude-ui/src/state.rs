use crate::types::{MessageRole, SessionInfo};
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InstanceConfig {
    pub id: String,
    pub name: String,
    pub url: String,
    pub auth_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Idle,
    Running,
    WaitingPermission,
    Finished,
    Error(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: String,
    pub finished: bool,
    pub expanded: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessage {
    pub id: String,
    pub role: MessageRole,
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub is_streaming: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PermissionRequest {
    pub tool_call_id: String,
    pub tool_name: String,
    pub input_preview: String,
}

#[derive(Clone, Copy, PartialEq)]
pub struct AppState {
    pub instances: Signal<Vec<InstanceConfig>>,
    pub active_instance_idx: Signal<Option<usize>>,
    pub active_thread_id: Signal<Option<String>>,
    pub sessions: Signal<Vec<SessionInfo>>,
    pub messages: Signal<Vec<ChatMessage>>,
    pub pending_permission: Signal<Option<PermissionRequest>>,
    pub run_state: Signal<RunState>,
    pub sidebar_collapsed: Signal<bool>,
}

impl AppState {
    pub fn init() -> Self {
        Self {
            instances: use_signal(Vec::new),
            active_instance_idx: use_signal(|| None),
            active_thread_id: use_signal(|| None),
            sessions: use_signal(Vec::new),
            messages: use_signal(Vec::new),
            pending_permission: use_signal(|| None),
            run_state: use_signal(|| RunState::Idle),
            sidebar_collapsed: use_signal(|| false),
        }
    }
}
