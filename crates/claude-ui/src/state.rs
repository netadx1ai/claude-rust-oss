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

#[derive(Debug, Clone, PartialEq)]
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

#[derive(Clone, PartialEq)]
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
    pub fn new() -> Self {
        Self {
            instances: Signal::new(vec![]),
            active_instance_idx: Signal::new(None),
            active_thread_id: Signal::new(None),
            sessions: Signal::new(vec![]),
            messages: Signal::new(vec![]),
            pending_permission: Signal::new(None),
            run_state: Signal::new(RunState::Idle),
            sidebar_collapsed: Signal::new(false),
        }
    }
}
