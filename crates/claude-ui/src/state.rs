use crate::types::{MessageRole, SessionInfo};
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

// ── Instance config ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InstanceConfig {
    pub id: String,
    pub name: String,
    pub url: String,
    pub auth_token: Option<String>,
}

// ── Run state ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    Idle,
    Running,
    WaitingPermission,
    Finished,
    Error(String),
}

// ── Tool call ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub input: String,
    pub finished: bool,
    pub expanded: bool,
    pub result: Option<String>,
    pub is_error: bool,
}

// ── Chat message ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct ChatMessage {
    pub id: String,
    pub role: MessageRole,
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub is_streaming: bool,
    pub thinking: Option<String>,
}

// ── Permission request ───────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct PermissionRequest {
    pub tool_call_id: String,
    pub tool_name: String,
    pub input_preview: String,
}

// ── Usage info ───────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Default)]
pub struct UsageInfo {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_usd: f64,
    pub model: Option<String>,
}

// ── Toast notifications ──────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: String,
    pub message: String,
    pub kind: ToastKind,
    pub created_at: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
    Warning,
}

// ── Settings ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub theme: Theme,
    pub model: String,
    pub effort: EffortLevel,
    pub show_thinking: bool,
    pub auto_scroll: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            model: String::new(),
            effort: EffortLevel::High,
            show_thinking: true,
            auto_scroll: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffortLevel {
    Low,
    Medium,
    High,
    Max,
}

impl EffortLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            EffortLevel::Low => "low",
            EffortLevel::Medium => "medium",
            EffortLevel::High => "high",
            EffortLevel::Max => "max",
        }
    }
}

// ── Slash commands ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct SlashCommand {
    pub name: &'static str,
    pub description: &'static str,
    pub category: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommand] = &[
    SlashCommand { name: "/clear", description: "Clear conversation", category: "Session" },
    SlashCommand { name: "/compact", description: "Compact context window", category: "Session" },
    SlashCommand { name: "/cost", description: "Show token usage & cost", category: "Info" },
    SlashCommand { name: "/help", description: "Show help", category: "Info" },
    SlashCommand { name: "/model", description: "Switch model", category: "Config" },
    SlashCommand { name: "/theme", description: "Toggle light/dark theme", category: "Config" },
    SlashCommand { name: "/settings", description: "Open settings", category: "Config" },
    SlashCommand { name: "/export", description: "Export conversation", category: "Tools" },
    SlashCommand { name: "/diff", description: "Show recent file changes", category: "Tools" },
    SlashCommand { name: "/status", description: "Show session status", category: "Info" },
    SlashCommand { name: "/new", description: "New session", category: "Session" },
];

// ── App state ────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
pub struct AppState {
    // Connection
    pub instances: Signal<Vec<InstanceConfig>>,
    pub active_instance_idx: Signal<Option<usize>>,
    pub active_thread_id: Signal<Option<String>>,
    pub sessions: Signal<Vec<SessionInfo>>,

    // Conversation
    pub messages: Signal<Vec<ChatMessage>>,
    pub pending_permission: Signal<Option<PermissionRequest>>,
    pub run_state: Signal<RunState>,

    // UI
    pub sidebar_collapsed: Signal<bool>,
    pub show_settings: Signal<bool>,
    pub show_search: Signal<bool>,
    pub search_query: Signal<String>,
    pub show_command_palette: Signal<bool>,

    // Info
    pub usage: Signal<UsageInfo>,
    pub toasts: Signal<Vec<Toast>>,
    pub settings: Signal<Settings>,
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
            show_settings: use_signal(|| false),
            show_search: use_signal(|| false),
            search_query: use_signal(String::new),
            show_command_palette: use_signal(|| false),
            usage: use_signal(UsageInfo::default),
            toasts: use_signal(Vec::new),
            settings: use_signal(Settings::default),
        }
    }

    pub fn add_toast(mut self, message: String, kind: ToastKind) {
        let toast = Toast {
            id: uuid::Uuid::new_v4().to_string(),
            message,
            kind,
            created_at: js_sys::Date::now(),
        };
        self.toasts.write().push(toast);
    }
}
