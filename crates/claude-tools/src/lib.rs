//! # claude-tools
//!
//! Implements all built-in tools for Claude Code.
//!
//! This crate provides:
//! - The [`Tool`] trait that every tool must implement
//! - [`ToolRegistry`] for lookup by name or alias
//! - [`ToolContext`] carrying per-invocation state (cwd, permissions, etc.)
//! - [`ToolResult`] / [`ToolResultBlock`] for structured output
//! - Concrete tool implementations (Bash, Read, Edit, Write, Glob, Grep, etc.)
//! - [`ToolDispatcher`] for orchestrating parallel/sequential execution

pub mod agent;
pub mod bash;
pub mod cron;
pub mod image_resize;
pub mod dispatch;
pub mod edit;
pub mod glob_tool;
pub mod grep_tool;
pub mod interaction;
pub mod lsp;
pub mod mcp_tools;
pub mod memory;
pub mod remote_trigger;
pub mod notebook;
pub mod read;
pub mod search;
pub mod skill;
pub mod task;
pub mod team;
pub mod web;
pub mod worktree;
pub mod write;

// Re-exports of the core abstractions.
pub use dispatch::ToolDispatcher;

use anyhow::Result;
use async_trait::async_trait;
use claude_memory::MemoryBackendWrapper;
use claude_mcp::McpManager;
use claude_permissions::checker::PermissionChecker;
use claude_skills::hooks::HookRunner;
use claude_skills::SkillRegistry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::RwLock;

// ---------------------------------------------------------------------------
// MCP polling subscription registry
// ---------------------------------------------------------------------------

/// One active MCP polling subscription.
pub struct McpSubscription {
    /// MCP server name.
    pub server: String,
    /// Resource URI being polled.
    pub uri: String,
    /// Polling interval in milliseconds.
    pub interval_ms: u64,
    /// Set to `true` to stop the background polling task.
    pub abort: Arc<AtomicBool>,
}

/// Map of `subscription_id` → [`McpSubscription`].
pub type McpSubscriptionMap = Arc<RwLock<HashMap<String, McpSubscription>>>;

// ---------------------------------------------------------------------------
// Tool trait
// ---------------------------------------------------------------------------

/// Context passed when building the tool prompt description for the API.
#[derive(Debug, Clone, Default)]
pub struct ToolPromptContext {
    /// The project working directory.
    pub cwd: PathBuf,
    /// Operating system name (e.g. "darwin", "linux").
    pub os: String,
    /// Shell (e.g. "zsh", "bash").
    pub shell: String,
    /// Whether the session has MCP tools.
    pub has_mcp_tools: bool,
}

/// The primary trait every tool must implement.
#[async_trait]
pub trait Tool: Send + Sync {
    /// Canonical name of the tool (e.g. "Bash", "Read").
    fn name(&self) -> &str;

    /// Alternative names for lookup (e.g. "FileRead" → "Read").
    fn aliases(&self) -> Vec<&str> {
        vec![]
    }

    /// Short one-line description.
    fn description(&self) -> &str;

    /// Full prompt description sent to the model.
    fn prompt(&self, ctx: &ToolPromptContext) -> String;

    /// JSON Schema for the `input` object.
    fn input_schema(&self) -> serde_json::Value;

    /// Whether this tool is currently enabled.
    fn is_enabled(&self) -> bool {
        true
    }

    /// Whether the tool can safely run concurrently with the given input.
    fn is_concurrency_safe(&self, _input: &serde_json::Value) -> bool {
        false
    }

    /// Whether the invocation is read-only (no side effects).
    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    /// Whether this tool's schema should be deferred (loaded on demand).
    fn should_defer(&self) -> bool {
        false
    }

    /// Maximum result size in characters before truncation.
    fn max_result_size_chars(&self) -> usize {
        100_000
    }

    /// Validate input before execution. Return `Err` for invalid inputs.
    async fn validate_input(&self, input: &serde_json::Value, ctx: &ToolContext) -> Result<()>;

    /// Execute the tool and return a result.
    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult>;

    /// Format a [`ToolResult`] into the API content block shape.
    fn format_result(&self, result: &ToolResult, tool_use_id: &str) -> ToolResultBlock {
        match result {
            ToolResult::Text(text) => ToolResultBlock {
                tool_use_id: tool_use_id.to_string(),
                content: vec![ContentBlock::Text {
                    text: text.clone(),
                }],
                is_error: false,
            },
            ToolResult::Error(msg) => ToolResultBlock {
                tool_use_id: tool_use_id.to_string(),
                content: vec![ContentBlock::Text {
                    text: msg.clone(),
                }],
                is_error: true,
            },
            ToolResult::Image { media_type, data } => ToolResultBlock {
                tool_use_id: tool_use_id.to_string(),
                content: vec![ContentBlock::Image {
                    source: ImageSource {
                        media_type: media_type.clone(),
                        data: data.clone(),
                    },
                }],
                is_error: false,
            },
            ToolResult::Mixed(blocks) => ToolResultBlock {
                tool_use_id: tool_use_id.to_string(),
                content: blocks.clone(),
                is_error: false,
            },
        }
    }
}

// ---------------------------------------------------------------------------
// ToolContext — per-invocation state
// ---------------------------------------------------------------------------

/// Snapshot of a file at the time it was read.
#[derive(Debug, Clone)]
pub struct FileSnapshot {
    /// Modified time in seconds since epoch.
    pub mtime: i64,
    /// Hash of the file content (used for content-equality fallback).
    pub content_hash: u64,
}

/// State about which files have been read in the conversation.
#[derive(Debug, Clone, Default)]
pub struct ReadFileState {
    /// Map of file path → last known modified time (seconds since epoch).
    pub files: HashMap<PathBuf, i64>,
    /// Map of file path → snapshot (mtime + content hash).
    pub snapshots: HashMap<PathBuf, FileSnapshot>,
}

impl ReadFileState {
    pub fn mark_read(&mut self, path: PathBuf, mtime: i64) {
        self.files.insert(path, mtime);
    }

    /// Mark a file as read, storing both mtime and a content hash.
    pub fn mark_read_with_hash(&mut self, path: PathBuf, mtime: i64, content_hash: u64) {
        self.files.insert(path.clone(), mtime);
        self.snapshots.insert(path, FileSnapshot { mtime, content_hash });
    }

    pub fn has_read(&self, path: &PathBuf) -> bool {
        self.files.contains_key(path)
    }

    pub fn last_mtime(&self, path: &PathBuf) -> Option<i64> {
        self.files.get(path).copied()
    }

    /// Return the content hash recorded when the file was last read.
    pub fn last_content_hash(&self, path: &PathBuf) -> Option<u64> {
        self.snapshots.get(path).map(|s| s.content_hash)
    }
}

/// Background task type tag sent over the status channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BgTaskKind {
    LocalBash,
    LocalAgent,
}

/// Background task status sent over the status channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BgTaskState {
    Running,
    Completed,
    Failed,
    Stopped,
}

/// Message sent over `background_status_tx` to update the TUI.
#[derive(Debug, Clone)]
pub struct BgStatusMsg {
    pub id: String,
    pub description: String,
    pub kind: BgTaskKind,
    pub state: BgTaskState,
}

/// Background task tracking.
#[derive(Debug, Clone)]
pub struct BackgroundTask {
    pub id: String,
    pub description: String,
    pub output: Arc<RwLock<String>>,
    pub completed: Arc<AtomicBool>,
    /// When this task was spawned (for idle detection).
    pub started_at: std::time::Instant,
    /// Handle to abort the spawned task (for bash kill).
    pub abort_handle: Option<tokio::task::AbortHandle>,
}

/// Per-invocation context carrying environment and shared state.
#[derive(Clone)]
pub struct ToolContext {
    /// Current working directory.
    pub cwd: PathBuf,
    /// Permission checker.
    pub permission_checker: Arc<PermissionChecker>,
    /// Signal to abort execution.
    pub abort_signal: Arc<AtomicBool>,
    /// Tracks which files have been read.
    pub read_file_state: Arc<RwLock<ReadFileState>>,
    /// Background tasks by ID.
    pub background_tasks: Arc<RwLock<HashMap<String, BackgroundTask>>>,
    /// Session ID for agent spawning.
    pub session_id: String,
    /// OS type string.
    pub os: String,
    /// Shell type string.
    pub shell: String,
    /// Preferred shell for command execution (e.g. "bash", "zsh", "sh", "fish").
    /// If `None`, falls back to the `SHELL` env var, then to "bash".
    pub preferred_shell: Option<String>,
    /// Agent spawner for the Agent tool. `None` if sub-agent spawning is
    /// not available (e.g. in a sub-agent that disallows the Agent tool).
    pub agent_spawner: Option<Arc<dyn agent::AgentSpawner>>,
    /// Subagent manager for team/swarm coordination and message passing.
    pub subagent_manager: Option<Arc<claude_agent::SubagentManager>>,
    /// Team name if this agent is part of a swarm.
    pub team_name: Option<String>,
    /// Glob patterns for paths that should be denied/excluded from Glob and
    /// Grep search results. Populated from permission deny rules.
    pub denied_path_patterns: Vec<String>,
    /// Whether token-saver output mode is enabled.
    /// When true, large bash output is compressed to first+last 500 chars.
    pub token_saver: bool,
    /// Optional MCP manager for calling MCP tools directly.
    pub mcp_manager: Option<Arc<McpManager>>,
    /// Active MCP polling subscriptions for SubscribePolling/UnsubscribePolling tools.
    pub mcp_subscriptions: McpSubscriptionMap,
    /// Optional skill registry for SkillTool direct execution.
    pub skill_registry: Option<Arc<SkillRegistry>>,
    /// Hook runner for firing lifecycle hooks (SubagentStart, SubagentStop, etc.).
    pub hook_runner: Arc<HookRunner>,
    /// Channel for AskUserQuestion tool to request user input.
    /// The tool sends (question_text, oneshot_sender) and blocks until
    /// the UI responds with the user's answer via the oneshot.
    pub user_question_tx: Option<tokio::sync::mpsc::UnboundedSender<UserQuestionRequest>>,
    /// Live permission mode shared with the agent loop.
    /// ExitPlanMode tool writes the requested mode here so the host
    /// switches enforcement tier without a round-trip message.
    pub live_permission_mode: Option<Arc<std::sync::Mutex<claude_permissions::PermissionMode>>>,
    /// Plugin manager populated at CLI startup.
    /// Tools that support plugin hooks receive this reference.
    pub plugins: Option<Arc<claude_config::PluginManager>>,
    /// Channel to inject background agent completion messages as user turns.
    /// Set by the REPL; when a background agent finishes, the agent tool sends
    /// the formatted completion string here so the main loop processes it.
    pub background_completion_tx: Option<Arc<tokio::sync::mpsc::UnboundedSender<String>>>,
    /// Channel to send background task status updates to the TUI.
    pub background_status_tx: Option<Arc<tokio::sync::mpsc::UnboundedSender<BgStatusMsg>>>,
    /// Snapshot of the parent conversation for fork sub-agents.
    /// When a Fork subagent is spawned, this is pre-populated with the parent's
    /// current conversation messages so the sub-agent inherits full context.
    pub parent_conversation_snapshot: Option<Vec<claude_api::types::Message>>,
    /// Optional memory backend for memory tools (MemoryStore, MemorySearch, MemoryGc).
    pub memory_backend: Option<Arc<MemoryBackendWrapper>>,
    /// OAuth access token for claude.ai API calls (RemoteTrigger, etc.).
    pub oauth_access_token: Option<String>,
    /// Organization UUID for org-scoped API calls.
    pub org_uuid: Option<String>,
    /// Anthropic API base URL override.
    pub api_base_url: Option<String>,
}

/// A request from the AskUserQuestion tool to the UI layer.
#[derive(Debug)]
pub struct UserQuestionRequest {
    /// The question to display.
    pub question: String,
    /// Optional structured choices (the raw JSON value from the tool input).
    pub options: Option<serde_json::Value>,
    /// Oneshot channel to send the user's response back.
    pub response_tx: tokio::sync::oneshot::Sender<String>,
}

impl std::fmt::Debug for ToolContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolContext")
            .field("cwd", &self.cwd)
            .field("session_id", &self.session_id)
            .field("os", &self.os)
            .field("shell", &self.shell)
            .field("agent_spawner", &self.agent_spawner.as_ref().map(|_| ".."))
            .finish_non_exhaustive()
    }
}

impl ToolContext {
    pub fn is_aborted(&self) -> bool {
        self.abort_signal.load(Ordering::Relaxed)
    }

    /// Resolve the shell to use for command execution.
    ///
    /// Priority: `preferred_shell` field > `SHELL` env var > "bash".
    /// Only allows known shells: bash, zsh, sh, fish.
    /// Returns the full path to the shell for compatibility with sandbox-exec.
    pub fn resolve_shell(&self) -> String {
        // Helper to get full path for known shells.
        fn get_shell_path(shell_name: &str) -> Option<String> {
            match shell_name {
                "bash" => Some("/bin/bash".to_string()),
                "zsh" => Some("/bin/zsh".to_string()),
                "sh" => Some("/bin/sh".to_string()),
                "fish" => {
                    // fish may not be in standard location, try PATH.
                    which::which("fish")
                        .ok()
                        .map(|p| p.to_string_lossy().to_string())
                }
                _ => None,
            }
        }

        // If preferred_shell is set, use it.
        if let Some(ref pref) = self.preferred_shell {
            let shell_name = std::path::Path::new(pref.as_str())
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(pref.as_str());
            if let Some(path) = get_shell_path(shell_name) {
                return path;
            }
            // Unknown shell, fall through.
        }

        // Try SHELL env var.
        if let Ok(env_shell) = std::env::var("SHELL") {
            let shell_name = std::path::Path::new(&env_shell)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&env_shell);
            if let Some(path) = get_shell_path(shell_name) {
                return path;
            }
        }

        // Default to bash.
        "/bin/bash".to_string()
    }
}

// ---------------------------------------------------------------------------
// ToolResult and API output types
// ---------------------------------------------------------------------------

/// The result of executing a tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ToolResult {
    /// Plain text output.
    Text(String),
    /// Error message.
    Error(String),
    /// Base64 image data.
    Image {
        media_type: String,
        data: String,
    },
    /// Multiple content blocks.
    Mixed(Vec<ContentBlock>),
}

/// A single content block within a tool result.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text { text: String },
    Image { source: ImageSource },
    ToolReference { tool_name: String, schema: serde_json::Value },
}

/// Image data for content blocks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageSource {
    pub media_type: String,
    pub data: String,
}

/// Formatted tool result ready for the API.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResultBlock {
    pub tool_use_id: String,
    pub content: Vec<ContentBlock>,
    pub is_error: bool,
}

// ---------------------------------------------------------------------------
// ToolRegistry
// ---------------------------------------------------------------------------

/// Holds all registered tools and provides lookup by name or alias.
pub struct ToolRegistry {
    tools: Vec<Box<dyn Tool>>,
    name_index: HashMap<String, usize>,
}

impl ToolRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self {
            tools: Vec::new(),
            name_index: HashMap::new(),
        }
    }

    /// Register a tool.
    pub fn register(&mut self, tool: Box<dyn Tool>) {
        let idx = self.tools.len();
        let name = tool.name().to_lowercase();
        self.name_index.insert(name, idx);
        for alias in tool.aliases() {
            self.name_index.insert(alias.to_lowercase(), idx);
        }
        self.tools.push(tool);
    }

    /// Look up a tool by name or alias (case-insensitive).
    pub fn get(&self, name: &str) -> Option<&dyn Tool> {
        self.name_index
            .get(&name.to_lowercase())
            .map(|&idx| self.tools[idx].as_ref())
    }

    /// Iterate over all registered tools.
    pub fn iter(&self) -> impl Iterator<Item = &dyn Tool> {
        self.tools.iter().map(|t| t.as_ref())
    }

    /// Number of registered tools.
    pub fn len(&self) -> usize {
        self.tools.len()
    }

    /// Whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// Get all enabled tool names.
    pub fn enabled_tool_names(&self) -> Vec<&str> {
        self.tools
            .iter()
            .filter(|t| t.is_enabled())
            .map(|t| t.name())
            .collect()
    }
}

impl Default for ToolRegistry {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// PluginScriptTool — thin wrapper for a plugin-declared tool
// ---------------------------------------------------------------------------

/// A tool backed by a plugin manifest declaration.
///
/// Plugin tools are declared in `plugin.json` under the `tools` array.
/// They delegate execution to the plugin's server entry point via the
/// `PluginManager::invoke_hook` mechanism; if no plugin manager is
/// attached they return a clear error so the model understands the state.
pub struct PluginScriptTool {
    /// Fully-qualified name: `<plugin_name>.<tool_name>`.
    pub tool_name: String,
    /// Human-readable description from the plugin manifest.
    pub tool_description: String,
}

#[async_trait]
impl Tool for PluginScriptTool {
    fn name(&self) -> &str {
        &self.tool_name
    }

    fn description(&self) -> &str {
        &self.tool_description
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        self.tool_description.clone()
    }

    fn input_schema(&self) -> serde_json::Value {
        // Accept any JSON object — the plugin defines its own schema.
        serde_json::json!({
            "type": "object",
            "properties": {
                "input": {
                    "type": "object",
                    "description": "Tool input forwarded to the plugin entry point."
                }
            }
        })
    }

    async fn validate_input(&self, _input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        if let Some(ref pm) = ctx.plugins {
            let env: HashMap<String, String> = HashMap::from([
                ("CLAUDE_TOOL_NAME".to_string(), self.tool_name.clone()),
                ("CLAUDE_TOOL_INPUT".to_string(), input.to_string()),
            ]);
            // Use the tool name as the hook name so the plugin entry point can
            // dispatch on it.
            match pm.invoke_hook(&self.tool_name, &env).await {
                Ok(outputs) => return Ok(ToolResult::Text(outputs.join("\n"))),
                Err(e) => {
                    return Ok(ToolResult::Error(format!(
                        "Plugin tool '{}' invocation failed: {}",
                        self.tool_name, e
                    )));
                }
            }
        }
        Ok(ToolResult::Error(format!(
            "Plugin tool '{}' is not available: no plugin manager in context.",
            self.tool_name
        )))
    }
}

// ---------------------------------------------------------------------------
// Built-in registration
// ---------------------------------------------------------------------------

/// Create a [`ToolRegistry`] populated with all built-in tools.
pub fn register_builtin_tools() -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    registry.register(Box::new(bash::BashTool));
    registry.register(Box::new(read::ReadTool));
    registry.register(Box::new(edit::EditTool));
    registry.register(Box::new(write::WriteTool));
    registry.register(Box::new(glob_tool::GlobTool));
    registry.register(Box::new(grep_tool::GrepTool));
    registry.register(Box::new(agent::AgentTool));
    registry.register(Box::new(web::WebFetchTool));
    registry.register(Box::new(web::WebSearchTool));
    registry.register(Box::new(notebook::NotebookEditTool));
    registry.register(Box::new(task::TodoWriteTool));
    registry.register(Box::new(task::TaskOutputTool));
    registry.register(Box::new(task::TaskStopTool));
    registry.register(Box::new(interaction::AskUserQuestionTool));
    registry.register(Box::new(interaction::ExitPlanModeTool));
    registry.register(Box::new(interaction::ConfigTool));
    registry.register(Box::new(worktree::EnterWorktreeTool));
    registry.register(Box::new(worktree::ExitWorktreeTool));
    registry.register(Box::new(search::ToolSearchTool));
    // MCP resource tools
    registry.register(Box::new(mcp_tools::ListMcpResourcesTool));
    registry.register(Box::new(mcp_tools::ReadMcpResourceTool));
    registry.register(Box::new(mcp_tools::SubscribeMcpResourceTool));
    registry.register(Box::new(mcp_tools::UnsubscribeMcpResourceTool));
    registry.register(Box::new(mcp_tools::SubscribePollingTool));
    registry.register(Box::new(mcp_tools::UnsubscribePollingTool));
    registry.register(Box::new(mcp_tools::McpTool));
    // Team tools
    registry.register(Box::new(team::SendMessageTool));
    registry.register(Box::new(team::ReadMessagesTool));
    registry.register(Box::new(team::TeamCreateTool));
    registry.register(Box::new(team::TeamDeleteTool));
    // Skill tool
    registry.register(Box::new(skill::SkillTool));
    // LSP tool
    registry.register(Box::new(lsp::LspTool));
    // Cron tools
    registry.register(Box::new(cron::CronCreateTool));
    registry.register(Box::new(cron::CronDeleteTool));
    registry.register(Box::new(cron::CronListTool));
    // Memory tools (only active when memory backend is wired)
    registry.register(Box::new(memory::MemoryStoreTool));
    registry.register(Box::new(memory::MemorySearchTool));
    registry.register(Box::new(memory::MemoryGcTool));
    // Remote trigger (CCR scheduled agents)
    registry.register(Box::new(remote_trigger::RemoteTriggerTool));
    registry
}
