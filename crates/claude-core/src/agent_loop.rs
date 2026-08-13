//! The main agent loop — the while(true) loop that drives the conversation.
//!
//! This is the Rust equivalent of the JavaScript VuY agent loop. It:
//! 1. Builds the API request from conversation state
//! 2. Sends the request and processes the streaming response
//! 3. Dispatches tool calls
//! 4. Injects tool results back into the conversation
//! 5. Manages compaction when approaching context limits
//! 6. Handles max-output recovery
//! 7. Runs stop hooks before exiting

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use claude_api::types::{Message, Usage};
use claude_api::{
    request::{MessageParam, MessagesRequest, SystemPrompt},
    AnyClient, AnthropicClient, RetryConfig, RetryWrapper,
};
use claude_permissions::{PermissionChecker, PermissionDecision};
use claude_skills::hooks::{HookRunner, HookType};
use claude_skills::loader::{load_project_skills, load_user_skills};
use claude_skills::registry::register_builtin_skills;
use claude_tools::{ToolContext, ToolRegistry};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{error, info, warn};

use claude_memory::MemoryBackendWrapper;

use crate::attachments::{Attachments, DateChangeDetector};
use crate::checkpoints::{self};
use claude_config::checkpoint::CheckpointManager;
use crate::compaction::{self, CompactionConfig};
use crate::conversation::Conversation;
use crate::events::{AgentEvent, AgentEventSender};
use crate::turn::{self, CompactTracking, TurnOutcome};

/// Maximum number of max-output recovery retries per turn.
const MAX_OUTPUT_RECOVERY_LIMIT: u32 = 3;

/// Number of recent turns whose tool_result content is preserved during microcompact.
const MICROCOMPACT_KEEP_RECENT_TURNS: usize = 6;

/// Configuration for the agent loop.
#[derive(Debug, Clone)]
pub struct AgentLoopConfig {
    /// The model to use.
    pub model: String,
    /// Maximum number of turns before stopping (0 = unlimited).
    pub max_turns: u32,
    /// System prompt sections.
    pub system_prompt: SystemPrompt,
    /// Tool definitions for the API.
    pub tool_definitions: Vec<claude_api::ToolDefinition>,
    /// Compaction configuration.
    pub compaction: CompactionConfig,
    /// Maximum output tokens per response.
    pub max_output_tokens: u64,
    /// Current working directory for tool execution.
    pub cwd: PathBuf,
    /// Operating system name (e.g. "darwin", "linux").
    pub os: String,
    /// Shell (e.g. "zsh", "bash").
    pub shell: String,
    /// Session ID for tool context.
    pub session_id: String,
    /// Pre-resolved project directory. When workspace_local=true, this points
    /// to `{cwd}/.claude/`; otherwise `~/.claude/projects/{hash}/`.
    pub project_dir: PathBuf,
    /// Effort level for thinking budget ("low", "medium", "high", "max").
    pub effort_level: Option<String>,
    /// Maximum budget in USD. If set, the loop stops when cumulative cost exceeds this.
    pub max_budget_usd: Option<f64>,
    /// JSON Schema for structured output validation (print mode).
    pub json_schema: Option<String>,
    /// Glob patterns for paths the agent must not access.
    pub denied_path_patterns: Vec<String>,
}

/// A user's response to a permission prompt.
///
/// Mirrors the TUI/relay `PermissionResponse` so that the agent loop can
/// receive permission decisions without depending on TUI types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionResponseAction {
    /// Allow this single invocation.
    AllowOnce,
    /// Always allow this tool for the rest of the session.
    AllowAlways,
    /// Deny this single invocation.
    Deny,
    /// Always deny this tool for the rest of the session.
    DenyAlways,
}

/// The reason the agent loop exited.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExitReason {
    /// The model reached a natural stopping point (end_turn).
    Completed,
    /// Streaming was aborted by the user (Ctrl+C).
    AbortedStreaming,
    /// Tool execution was aborted by the user.
    AbortedTools,
    /// The maximum number of turns was reached.
    MaxTurns,
    /// The context window blocking limit was reached.
    BlockingLimit,
    /// A stop hook prevented the loop from continuing.
    StopHookPrevented,
    /// The API returned a non-retryable error.
    ModelError(String),
    /// An image processing error occurred.
    ImageError(String),
    /// The prompt was too long even after compaction.
    PromptTooLong,
    /// A stop hook triggered loop termination.
    HookStopped(String),
}

/// The result of running the agent loop.
#[derive(Debug, Clone)]
pub struct AgentLoopResult {
    /// Why the loop exited.
    pub exit_reason: ExitReason,
    /// The final conversation state.
    pub turn_count: u32,
    /// Total usage accumulated across all turns.
    pub total_usage: Usage,
}

/// The main agent loop.
pub struct AgentLoop {
    /// Configuration.
    config: AgentLoopConfig,
    /// The API client wrapped with retry logic.
    client: Arc<AnyClient>,
    /// Retry configuration.
    retry_config: RetryConfig,
    /// Permission checker.
    permission_checker: Arc<PermissionChecker>,
    /// Hook runner.
    hook_runner: Arc<HookRunner>,
    /// Abort signal — set to true to abort the current operation.
    abort: Arc<AtomicBool>,
    /// Event sender for the UI.
    event_tx: AgentEventSender,
    /// Tool registry for executing tool calls.
    tool_registry: Arc<ToolRegistry>,
    /// Agent spawner for the Agent tool (sub-agent support).
    agent_spawner: Option<Arc<dyn claude_tools::agent::AgentSpawner>>,
    /// Subagent manager for team/swarm coordination.
    subagent_manager: Option<Arc<claude_agent::SubagentManager>>,
    /// Channel for AskUserQuestion tool to request user input.
    user_question_tx: Option<tokio::sync::mpsc::UnboundedSender<claude_tools::UserQuestionRequest>>,
    /// Persistent read-file state across all turns in the conversation.
    read_file_state: Arc<RwLock<claude_tools::ReadFileState>>,
    /// Persistent background tasks across all turns in the conversation.
    background_tasks: Arc<RwLock<std::collections::HashMap<String, claude_tools::BackgroundTask>>>,
    /// Optional MCP manager for calling MCP server tools.
    mcp_manager: Option<Arc<claude_mcp::McpManager>>,
    /// Active MCP polling subscriptions shared across all tool invocations.
    mcp_subscriptions: claude_tools::McpSubscriptionMap,
    /// Checkpoint manager for file state snapshots per turn.
    checkpoint_manager: Arc<Mutex<CheckpointManager>>,
    /// Tools the user chose "Allow Always" for this session — checked before
    /// delegating to permission_checker so repeated prompts are suppressed.
    session_always_allow: Mutex<std::collections::HashSet<String>>,
    /// Live permission mode — updated mid-session via ChangePermissionMode control command.
    live_permission_mode: Option<Arc<Mutex<claude_permissions::PermissionMode>>>,
    /// Channel to receive permission responses from the TUI.
    /// Each message is `(tool_use_id, action)`.
    perm_rx: Arc<tokio::sync::Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<(String, PermissionResponseAction)>>>>,
    /// Plugin manager populated at CLI startup.
    /// Provides hooks that fire before/after each agent turn.
    plugins: Option<Arc<claude_config::PluginManager>>,
    /// Channel to inject background agent completion messages as new user turns.
    background_completion_tx: Option<Arc<tokio::sync::mpsc::UnboundedSender<String>>>,
    /// Channel to send background task status updates (id, description, completed) to the TUI.
    background_status_tx: Option<Arc<tokio::sync::mpsc::UnboundedSender<claude_tools::BgStatusMsg>>>,
    /// Snapshot of the parent conversation, passed to fork sub-agents via ToolContext.
    /// Uses interior mutability so it can be updated during run() (which takes &self).
    parent_conversation_snapshot: Mutex<Option<Vec<Message>>>,
    /// Optional token manager for automatic OAuth token refresh on 401 errors.
    token_manager: Option<Arc<claude_config::TokenManager>>,
    /// Optional memory backend for per-turn context injection.
    memory_backend: Option<Arc<MemoryBackendWrapper>>,
}

impl AgentLoop {
    /// Create a new agent loop.
    pub fn new(
        config: AgentLoopConfig,
        client: Arc<AnyClient>,
        retry_config: RetryConfig,
        permission_checker: Arc<PermissionChecker>,
        hook_runner: Arc<HookRunner>,
        abort: Arc<AtomicBool>,
        event_tx: AgentEventSender,
        tool_registry: Arc<ToolRegistry>,
    ) -> Self {
        let _session_dir = claude_config::dirs::session_dir(&config.project_dir, &config.session_id);
        let session_id = config.session_id.clone();
        Self {
            config,
            client,
            retry_config,
            permission_checker,
            hook_runner,
            abort,
            event_tx,
            tool_registry,
            agent_spawner: None,
            subagent_manager: None,
            user_question_tx: None,
            read_file_state: Arc::new(RwLock::new(claude_tools::ReadFileState::default())),
            background_tasks: Arc::new(RwLock::new(std::collections::HashMap::new())),
            mcp_manager: None,
            mcp_subscriptions: Arc::new(RwLock::new(std::collections::HashMap::new())),
            checkpoint_manager: Arc::new(Mutex::new(CheckpointManager::new(&session_id))),
            session_always_allow: Mutex::new(std::collections::HashSet::new()),
            live_permission_mode: None,
            perm_rx: Arc::new(tokio::sync::Mutex::new(None)),
            plugins: None,
            background_completion_tx: None,
            background_status_tx: None,
            parent_conversation_snapshot: Mutex::new(None),
            token_manager: None,
            memory_backend: None,
        }
    }

    /// Attach a token manager for automatic OAuth token refresh.
    pub fn with_token_manager(mut self, tm: Arc<claude_config::TokenManager>) -> Self {
        self.token_manager = Some(tm);
        self
    }

    /// Attach a memory backend for per-turn context injection.
    pub fn with_memory_backend(mut self, backend: Arc<MemoryBackendWrapper>) -> Self {
        self.memory_backend = Some(backend);
        self
    }

    /// Set the user question channel for AskUserQuestion support.
    pub fn with_user_question_tx(
        mut self,
        tx: tokio::sync::mpsc::UnboundedSender<claude_tools::UserQuestionRequest>,
    ) -> Self {
        self.user_question_tx = Some(tx);
        self
    }

    /// Set the agent spawner for sub-agent support.
    pub fn with_agent_spawner(
        mut self,
        spawner: Arc<dyn claude_tools::agent::AgentSpawner>,
    ) -> Self {
        self.agent_spawner = Some(spawner);
        self
    }

    /// Set the subagent manager for team/swarm coordination.
    pub fn with_subagent_manager(
        mut self,
        manager: Arc<claude_agent::SubagentManager>,
    ) -> Self {
        self.subagent_manager = Some(manager);
        self
    }

    /// Set the permission response channel for receiving TUI permission decisions.
    ///
    /// The receiver is wrapped in `Arc<Mutex<Option<...>>>` so it can be shared
    /// across multiple `AgentLoop` instances (one per turn) without moving
    /// ownership.
    pub fn with_perm_rx(
        mut self,
        rx: Arc<tokio::sync::Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<(String, PermissionResponseAction)>>>>,
    ) -> Self {
        self.perm_rx = rx;
        self
    }

    /// Set a shared live permission mode (updated by ChangePermissionMode control commands).
    pub fn with_live_permission_mode(
        mut self,
        mode: Arc<Mutex<claude_permissions::PermissionMode>>,
    ) -> Self {
        self.live_permission_mode = Some(mode);
        self
    }

    /// Set the plugin manager for pre/post-turn hook invocation.
    pub fn with_plugins(mut self, plugins: Arc<claude_config::PluginManager>) -> Self {
        self.plugins = Some(plugins);
        self
    }

    /// Set the background completion channel for background agent notifications.
    pub fn with_background_completion_tx(
        mut self,
        tx: Arc<tokio::sync::mpsc::UnboundedSender<String>>,
    ) -> Self {
        self.background_completion_tx = Some(tx);
        self
    }

    /// Set the background status channel for TUI background task panel updates.
    pub fn with_background_status_tx(
        mut self,
        tx: Arc<tokio::sync::mpsc::UnboundedSender<claude_tools::BgStatusMsg>>,
    ) -> Self {
        self.background_status_tx = Some(tx);
        self
    }

    /// Share the background tasks map for external access (e.g., kill from TUI).
    pub fn background_tasks(&self) -> Arc<RwLock<std::collections::HashMap<String, claude_tools::BackgroundTask>>> {
        self.background_tasks.clone()
    }

    /// Use an external background tasks map (shared across turns).
    pub fn with_background_tasks(
        mut self,
        tasks: Arc<RwLock<std::collections::HashMap<String, claude_tools::BackgroundTask>>>,
    ) -> Self {
        self.background_tasks = tasks;
        self
    }

    /// Set a shared file checkpoint manager (for cross-turn undo support).
    pub fn with_file_checkpoint_manager(
        mut self,
        manager: Arc<Mutex<claude_config::checkpoint::CheckpointManager>>,
    ) -> Self {
        self.checkpoint_manager = manager;
        self
    }

    /// Set the MCP manager for calling MCP server tools.
    pub fn with_mcp_manager(
        mut self,
        manager: Arc<claude_mcp::McpManager>,
    ) -> Self {
        self.mcp_manager = Some(manager);
        self
    }

    /// Set the parent conversation snapshot for fork sub-agent context propagation.
    pub fn with_parent_conversation_snapshot(self, msgs: Vec<Message>) -> Self {
        *self.parent_conversation_snapshot.lock().unwrap() = Some(msgs);
        self
    }

    /// Run the agent loop to completion.
    ///
    /// This is the main entry point. It takes the conversation state and runs
    /// the loop until an exit condition is met.
    /// Run the agent loop, firing SessionStart and SessionEnd hooks around the inner loop.
    pub async fn run(&self, conversation: &mut Conversation) -> AgentLoopResult {
        let session_id = self.config.session_id.clone();

        // Fire SessionStart hook.
        {
            let mut env = std::collections::HashMap::new();
            env.insert("CLAUDE_SESSION_ID".to_string(), session_id.clone());
            let input = serde_json::json!({ "session_id": session_id });
            env.insert("HOOK_INPUT".to_string(), input.to_string());
            self.hook_runner.run_hooks(&HookType::SessionStart, &env);
            // Init hook fires once at the start (distinct from SessionStart for first-run setup).
            self.hook_runner.run_hooks(&HookType::Init, &env);
            // Setup hook fires after all initialization is complete.
            self.hook_runner.run_hooks(&HookType::Setup, &env);
        }

        // Start memory session (if backend active).
        let memory_session_id: Option<String> = if let Some(ref backend) = self.memory_backend {
            // Extract objective from the first user message (if already present).
            let objective = conversation
                .api_messages()
                .iter()
                .find(|m| matches!(m.role, claude_api::types::Role::User))
                .map(|m| m.text());
            backend.start_session(objective.as_deref()).await
        } else {
            None
        };

        // Spawn periodic Maintenance + TeammateIdle hook timer.
        let maintenance_hook_runner = self.hook_runner.clone();
        let maintenance_abort = self.abort.clone();
        let maintenance_bg_tasks = self.background_tasks.clone();
        let maintenance_handle = tokio::spawn(async move {
            let interval = std::time::Duration::from_secs(30 * 60);
            let idle_check_interval = std::time::Duration::from_secs(60);
            let idle_threshold = std::time::Duration::from_secs(60);
            let mut idle_ticker = tokio::time::interval(idle_check_interval);
            let mut maint_ticker = tokio::time::interval(interval);
            let mut notified_idle: std::collections::HashSet<String> = std::collections::HashSet::new();
            maint_ticker.tick().await;
            idle_ticker.tick().await;

            loop {
                tokio::select! {
                    _ = maint_ticker.tick() => {
                        if maintenance_abort.load(Ordering::Relaxed) { break; }
                        let env = std::collections::HashMap::new();
                        maintenance_hook_runner.run_hooks(&HookType::Maintenance, &env);
                    }
                    _ = idle_ticker.tick() => {
                        if maintenance_abort.load(Ordering::Relaxed) { break; }
                        if let Ok(tasks) = maintenance_bg_tasks.try_read() {
                            // Remove completed tasks from the notified set.
                            notified_idle.retain(|id| tasks.contains_key(id));
                            for (id, task) in tasks.iter() {
                                if !task.completed.load(Ordering::Relaxed)
                                    && task.started_at.elapsed() > idle_threshold
                                    && notified_idle.insert(id.clone())
                                {
                                    let mut env = std::collections::HashMap::new();
                                    env.insert("AGENT_ID".to_string(), id.clone());
                                    env.insert("IDLE_SECONDS".to_string(),
                                        task.started_at.elapsed().as_secs().to_string());
                                    maintenance_hook_runner.run_hooks(&HookType::TeammateIdle, &env);
                                }
                            }
                        }
                    }
                }
            }
        });

        let result = self.run_inner(conversation).await;

        // Cancel the maintenance timer on exit.
        maintenance_handle.abort();

        // End memory session (if started).
        if let (Some(backend), Some(mem_sid)) = (&self.memory_backend, &memory_session_id) {
            let summary = format!("Session ended: {:?}, {} turns", result.exit_reason, result.turn_count);
            backend.end_session(mem_sid, Some(&summary)).await;
        }

        // Fire SessionEnd hook.
        {
            let exit_reason = format!("{:?}", result.exit_reason);
            let mut env = std::collections::HashMap::new();
            env.insert("CLAUDE_SESSION_ID".to_string(), session_id.clone());
            env.insert("CLAUDE_EXIT_REASON".to_string(), exit_reason.clone());
            let input = serde_json::json!({ "session_id": session_id, "exit_reason": exit_reason });
            env.insert("HOOK_INPUT".to_string(), input.to_string());
            self.hook_runner.run_hooks(&HookType::SessionEnd, &env);
        }

        result
    }

    /// Inner agent loop — drives the conversation turns.
    async fn run_inner(&self, conversation: &mut Conversation) -> AgentLoopResult {
        let mut turn_count: u32 = 0;
        let mut total_usage = Usage::default();
        let mut compact_tracking = CompactTracking::new(self.config.compaction.auto_threshold());
        let mut max_output_recovery_count: u32 = 0;
        let mut has_attempted_reactive_compact = false;
        let mut date_detector = DateChangeDetector::new();

        loop {
            // --- Exit condition: abort signal ---
            if self.abort.load(Ordering::Relaxed) {
                info!("Agent loop aborted by signal");
                return AgentLoopResult {
                    exit_reason: ExitReason::AbortedStreaming,
                    turn_count,
                    total_usage,
                };
            }

            // --- Exit condition: max turns ---
            if self.config.max_turns > 0 && turn_count >= self.config.max_turns {
                info!("Agent loop reached max turns ({})", self.config.max_turns);
                return AgentLoopResult {
                    exit_reason: ExitReason::MaxTurns,
                    turn_count,
                    total_usage,
                };
            }

            // --- Exit condition: blocking limit ---
            let estimated = conversation.estimated_tokens();
            if compaction::is_at_blocking_limit(estimated, &self.config.compaction) {
                warn!(
                    "At blocking limit ({} tokens >= {})",
                    estimated,
                    self.config.compaction.blocking_limit()
                );
                return AgentLoopResult {
                    exit_reason: ExitReason::BlockingLimit,
                    turn_count,
                    total_usage,
                };
            }

            turn_count += 1;
            let _ = self.event_tx.send(AgentEvent::TurnStarted { turn: turn_count });

            // Fire pre-turn plugin hooks (errors are non-fatal).
            if let Some(ref plugins) = self.plugins {
                let env = std::collections::HashMap::new();
                if let Err(e) = plugins.invoke_hook("pre_turn", &env).await {
                    tracing::debug!("plugin pre_turn hook: {}", e);
                }
            }

            // --- Collect attachments ---
            let mut attachments = Attachments::new();
            if date_detector.check() {
                attachments.system_reminder = Some(format!(
                    "<system-reminder>\n# currentDate\nToday's date is {}.\n</system-reminder>",
                    date_detector.current_date()
                ));
            }
            if let Some(msg) = attachments.to_message() {
                conversation.push_synthetic(msg);
            }

            // --- Microcompact: truncate old tool_result content to save tokens ---
            {
                let api_msgs: Vec<Message> =
                    conversation.api_messages().into_iter().cloned().collect();
                let compacted = compaction::microcompact(&api_msgs, MICROCOMPACT_KEEP_RECENT_TURNS);
                let compacted_conv = compacted
                    .into_iter()
                    .map(|m| crate::conversation::ConversationMessage::new(m, None))
                    .collect();
                conversation.replace_messages(compacted_conv);
            }

            // --- Auto-compaction check ---
            if compact_tracking.should_compact(estimated) {
                // Fire PreCompact hook before compaction.
                {
                    let mut env = std::collections::HashMap::new();
                    env.insert("CLAUDE_SESSION_ID".to_string(), self.config.session_id.clone());
                    env.insert("ESTIMATED_TOKENS".to_string(), estimated.to_string());
                    self.hook_runner.run_hooks(&HookType::PreCompact, &env);
                }
                {
                    let mut env = std::collections::HashMap::new();
                    env.insert("NOTIFICATION_TYPE".to_string(), "context_approaching_limit".to_string());
                    env.insert("ESTIMATED_TOKENS".to_string(), estimated.to_string());
                    self.hook_runner.run_hooks(&HookType::Notification, &env);
                }
                let _ = self.event_tx.send(AgentEvent::Compacting);
                let api_messages: Vec<Message> =
                    conversation.api_messages().into_iter().cloned().collect();
                if let Some(result) =
                    compaction::autocompact(
                        &api_messages,
                        &self.config.compaction,
                        estimated,
                        Some(self.client.as_ref()),
                    )
                    .await
                {
                    info!(
                        "Auto-compaction saved ~{} tokens ({:?})",
                        result.tokens_saved, result.strategy
                    );

                    self.save_compaction_to_memory(
                        &format!("Compaction ({:?})", result.strategy),
                        result.tokens_saved,
                        turn_count,
                    )
                    .await;

                    let compacted = result
                        .messages
                        .into_iter()
                        .map(|m| crate::conversation::ConversationMessage::new(m, None))
                        .collect();
                    conversation.replace_messages(compacted);
                }
                compact_tracking.reset_cycle();
                let _ = self.event_tx.send(AgentEvent::CompactionDone);
            }

            // --- Per-turn memory injection ---
            self.inject_memory_context(conversation, turn_count).await;

            // --- Build API request ---
            let api_messages: Vec<MessageParam> = conversation
                .api_messages()
                .into_iter()
                .map(|m| MessageParam {
                    role: match m.role {
                        claude_api::types::Role::User => "user".to_string(),
                        claude_api::types::Role::Assistant => "assistant".to_string(),
                    },
                    content: m.content.clone(),
                })
                .collect();

            // Build thinking config from effort level setting.
            // Maps effort levels to thinking budget tokens (JS parity).
            let thinking = if let Some(ref effort) = self.config.effort_level {
                let budget = match effort.to_lowercase().as_str() {
                    "low" => 2000,
                    "med" | "medium" => 5000,
                    "high" => 10000,
                    "max" => 20000,
                    _ => 5000, // default to medium
                };
                Some(claude_api::ThinkingConfig::enabled(budget))
            } else {
                None
            };

            let request = MessagesRequest {
                model: self.config.model.clone(),
                messages: api_messages,
                max_tokens: self.config.max_output_tokens,
                system: Some(self.config.system_prompt.clone()),
                tools: self.config.tool_definitions.clone(),
                temperature: None,
                top_p: None,
                stop_sequences: Vec::new(),
                thinking,
                metadata: None,
            };

            // --- Send request and process stream (with non-streaming fallback) ---
            let (_abort_tx, abort_rx) = tokio::sync::watch::channel(false);
            let mut retry = RetryWrapper::new(
                self.client.clone(),
                self.retry_config.clone(),
                abort_rx,
            );
            if let Some(ref tm) = self.token_manager {
                retry = retry.with_token_manager(tm.clone());
            }

            // Create a streaming tool executor (Pi6 equivalent) that starts
            // executing concurrency-safe tools as soon as their content blocks
            // complete during streaming, before message_stop.
            let mut streaming_executor = crate::streaming_exec::StreamingToolExecutor::new(
                self.tool_registry.clone(),
            );

            let outcome = match retry
                .create_message_stream(request.clone(), None)
                .await
            {
                Ok(stream) => {
                    // Process the stream, feeding completed tool_use blocks to
                    // the streaming executor as they arrive.
                    turn::process_stream_with_executor(
                        stream,
                        &self.event_tx,
                        &self.abort,
                        &mut streaming_executor,
                        self,
                    )
                    .await
                }
                Err(stream_err) => {
                    // Discard any in-progress streaming tool executions.
                    streaming_executor.discard();
                    // Check for prompt_too_long errors first.
                    if let claude_api::error::Error::Api(ref api_err) = stream_err {
                        if api_err.is_context_overflow() {
                            {
                                let mut env = std::collections::HashMap::new();
                                env.insert("NOTIFICATION_TYPE".to_string(), "context_overflow".to_string());
                                self.hook_runner.run_hooks(&HookType::Notification, &env);
                            }
                            if !has_attempted_reactive_compact {
                                has_attempted_reactive_compact = true;
                                warn!("Prompt too long — attempting reactive compaction");
                                let api_msgs: Vec<Message> =
                                    conversation.api_messages().into_iter().cloned().collect();
                                if let Some(result) = compaction::reactive_compact(
                                    &api_msgs,
                                    &self.config.compaction,
                                    Some(self.client.as_ref()),
                                )
                                .await
                                {
                                    info!(
                                        "Reactive compaction saved ~{} tokens",
                                        result.tokens_saved
                                    );

                                    self.save_compaction_to_memory(
                                        "Reactive compaction",
                                        result.tokens_saved,
                                        turn_count,
                                    )
                                    .await;

                                    let compacted = result
                                        .messages
                                        .into_iter()
                                        .map(|m| {
                                            crate::conversation::ConversationMessage::new(m, None)
                                        })
                                        .collect();
                                    conversation.replace_messages(compacted);
                                    continue; // Retry the turn.
                                }
                            }
                            let _ = self.event_tx.send(AgentEvent::Error {
                                message: "Prompt too long: context window exceeded".to_string(),
                            });
                            return AgentLoopResult {
                                exit_reason: ExitReason::PromptTooLong,
                                turn_count,
                                total_usage,
                            };
                        }
                    }

                    // Non-streaming fallback (gap 1.8): on stream/connection errors,
                    // retry with a non-streaming call.
                    warn!(
                        "Streaming call failed ({}), falling back to non-streaming",
                        stream_err
                    );

                    let (_abort_tx2, abort_rx2) = tokio::sync::watch::channel(false);
                    let mut retry2 = RetryWrapper::new(
                        self.client.clone(),
                        self.retry_config.clone(),
                        abort_rx2,
                    );
                    if let Some(ref tm) = self.token_manager {
                        retry2 = retry2.with_token_manager(tm.clone());
                    }

                    match retry2.create_message(request, None).await {
                        Ok(message) => {
                            let usage = message.usage.clone().unwrap_or_default();
                            // Emit usage update for the non-streaming response.
                            let _ = self.event_tx.send(AgentEvent::UsageUpdate {
                                usage: usage.clone(),
                            });
                            turn::classify_turn_outcome(message, usage, None)
                        }
                        Err(e) => {
                            error!("Non-streaming fallback also failed: {}", e);
                            {
                                let mut env = std::collections::HashMap::new();
                                env.insert("NOTIFICATION_TYPE".to_string(), "model_error".to_string());
                                env.insert("ERROR".to_string(), e.to_string());
                                self.hook_runner.run_hooks(&HookType::Notification, &env);
                            }
                            let _ = self.event_tx.send(AgentEvent::Error {
                                message: e.to_string(),
                            });
                            return AgentLoopResult {
                                exit_reason: ExitReason::ModelError(e.to_string()),
                                turn_count,
                                total_usage,
                            };
                        }
                    }
                }
            };

            // Reset reactive compact flag on successful response.
            has_attempted_reactive_compact = false;

            match outcome {
                TurnOutcome::EndTurn { message, usage, .. } => {
                    // No tools to execute — discard any streaming state.
                    streaming_executor.discard();

                    merge_usage(&mut total_usage, &usage);
                    compact_tracking.should_compact(total_usage.input_tokens);
                    conversation.push_assistant(message);

                    // Budget enforcement: stop if cumulative cost exceeds max_budget_usd.
                    if let Some(budget) = self.config.max_budget_usd {
                        if let Some(cost) = claude_api::usage::calculate_cost(&total_usage, &self.config.model) {
                            if cost > budget {
                                info!("Budget exceeded: ${:.4} > ${:.2}", cost, budget);
                                let _ = self.event_tx.send(AgentEvent::Error {
                                    message: format!("Budget limit exceeded (${:.4} > ${:.2})", cost, budget),
                                });
                                return AgentLoopResult {
                                    exit_reason: ExitReason::Completed,
                                    turn_count,
                                    total_usage,
                                };
                            }
                        }
                    }

                    let _ = self
                        .event_tx
                        .send(AgentEvent::TurnCompleted { turn: turn_count });

                    // Fire post-turn plugin hooks (errors are non-fatal).
                    if let Some(ref plugins) = self.plugins {
                        let env = std::collections::HashMap::new();
                        if let Err(e) = plugins.invoke_hook("post_turn", &env).await {
                            tracing::debug!("plugin post_turn hook: {}", e);
                        }
                    }

                    // Run stop hooks.
                    let stop_results = self.hook_runner.run_hooks(
                        &HookType::Stop,
                        &std::collections::HashMap::new(),
                    );

                    // Forward stop hook stdout to the conversation as system messages.
                    for result in &stop_results {
                        if result.success {
                            let trimmed = result.stdout.trim();
                            if !trimmed.is_empty() {
                                info!("Stop hook produced output, forwarding to conversation");
                                let hook_msg = Message::user(format!(
                                    "<system-reminder>\nStop hook output:\n{}\n</system-reminder>",
                                    trimmed
                                ));
                                conversation.push_synthetic(hook_msg);
                            }
                        }
                    }

                    // Collect blocking errors from stop hooks.
                    let blocking_errors: Vec<String> = stop_results
                        .iter()
                        .filter(|r| r.is_blocking())
                        .filter_map(|r| r.blocking_error.clone())
                        .collect();

                    if !blocking_errors.is_empty() {
                        // Re-inject blocking errors as user messages and continue
                        // the loop so the model can address them (JS parity: gap 1.2).
                        for err in &blocking_errors {
                            warn!("Stop hook blocking error — re-injecting: {}", err);
                            let err_msg = Message::user(err.as_str());
                            conversation.push_synthetic(err_msg);
                        }
                        // Continue the loop instead of exiting.
                        continue;
                    }

                    return AgentLoopResult {
                        exit_reason: ExitReason::Completed,
                        turn_count,
                        total_usage,
                    };
                }

                TurnOutcome::ToolUse {
                    message,
                    tool_uses,
                    usage,
                    ..
                } => {
                    merge_usage(&mut total_usage, &usage);
                    compact_tracking.should_compact(total_usage.input_tokens);
                    conversation.push_assistant(message);

                    // Emit tool use events.
                    for tu in &tool_uses {
                        let _ = self.event_tx.send(AgentEvent::ToolUseStarted {
                            id: tu.id.clone(),
                            name: tu.name.clone(),
                            input: tu.input.clone(),
                        });
                    }

                    // Finish streaming tool execution (Pi6): collect results
                    // from tools that were already started during streaming,
                    // then execute any remaining sequential tools.
                    let tool_results = if streaming_executor.tool_count() > 0 {
                        info!(
                            "Streaming executor: {} tools started during stream, {} pending",
                            streaming_executor.in_progress_count(),
                            streaming_executor.tool_count() - streaming_executor.in_progress_count(),
                        );
                        streaming_executor.finish(self).await
                    } else {
                        // Fallback: no tools were captured during streaming
                        // (e.g. non-streaming fallback path). Execute normally.
                        self.execute_tools(&tool_uses).await
                    };

                    // Emit ToolUseCompleted events.
                    for (tu, result) in tool_uses.iter().zip(tool_results.iter()) {
                        if let claude_api::types::ContentBlock::ToolResult(rb) = result {
                            let _ = self.event_tx.send(AgentEvent::ToolUseCompleted {
                                id: tu.id.clone(),
                                name: tu.name.clone(),
                                result: rb.clone(),
                            });
                        }
                    }

                    // Push tool results as a user message.
                    conversation.push_tool_results(tool_results);

                    // Update parent conversation snapshot so fork sub-agents spawned
                    // in the next turn inherit the latest conversation context.
                    {
                        let snapshot: Vec<Message> =
                            conversation.api_messages().into_iter().cloned().collect();
                        *self.parent_conversation_snapshot.lock().unwrap() = Some(snapshot);
                    }

                    max_output_recovery_count = 0;

                    let _ = self
                        .event_tx
                        .send(AgentEvent::TurnCompleted { turn: turn_count });

                    // Fire post-turn plugin hooks (errors are non-fatal).
                    if let Some(ref plugins) = self.plugins {
                        let env = std::collections::HashMap::new();
                        if let Err(e) = plugins.invoke_hook("post_turn", &env).await {
                            tracing::debug!("plugin post_turn hook: {}", e);
                        }
                    }

                    // Continue to next turn.
                }

                TurnOutcome::MaxOutputTruncated { message, usage, .. } => {
                    // Discard any streaming tool state.
                    streaming_executor.discard();

                    merge_usage(&mut total_usage, &usage);
                    conversation.push_assistant(message);

                    if max_output_recovery_count < MAX_OUTPUT_RECOVERY_LIMIT {
                        max_output_recovery_count += 1;
                        info!(
                            "Max output recovery attempt {}/{}",
                            max_output_recovery_count, MAX_OUTPUT_RECOVERY_LIMIT
                        );

                        // Inject a resume message (gap 1.1 — exact wording from JS).
                        let resume_msg = Message::user(
                            "Output token limit hit. Resume directly -- no apology, no recap \
                             of what you were doing. Pick up mid-thought if that is where the \
                             cut happened. Break remaining work into smaller pieces.",
                        );
                        conversation.push_synthetic(resume_msg);
                        // Continue to next turn.
                    } else {
                        warn!("Max output recovery limit reached");
                        return AgentLoopResult {
                            exit_reason: ExitReason::Completed,
                            turn_count,
                            total_usage,
                        };
                    }
                }

                TurnOutcome::StreamError { error, usage } => {
                    // Discard any tools that were started during streaming.
                    streaming_executor.discard();

                    merge_usage(&mut total_usage, &usage);
                    let _ = self.event_tx.send(AgentEvent::Error {
                        message: error.clone(),
                    });

                    if self.abort.load(Ordering::Relaxed) {
                        return AgentLoopResult {
                            exit_reason: ExitReason::AbortedStreaming,
                            turn_count,
                            total_usage,
                        };
                    }

                    // Detect image processing errors and surface them distinctly.
                    let error_lower = error.to_lowercase();
                    if error_lower.contains("image")
                        || error_lower.contains("pdf")
                        || error_lower.contains("vision")
                        || error_lower.contains("could not process image")
                        || error_lower.contains("invalid image")
                    {
                        return AgentLoopResult {
                            exit_reason: ExitReason::ImageError(error),
                            turn_count,
                            total_usage,
                        };
                    }

                    return AgentLoopResult {
                        exit_reason: ExitReason::ModelError(error),
                        turn_count,
                        total_usage,
                    };
                }
            }
        }
    }

    /// Signal the agent loop to abort.
    pub fn abort(&self) {
        self.abort.store(true, Ordering::Relaxed);
    }

    /// Undo the last file modification by restoring from the most recent
    /// checkpoint for each tracked file.
    ///
    /// Returns a list of file paths that were restored, or an error.
    pub fn undo_last(&self) -> anyhow::Result<Vec<std::path::PathBuf>> {
        let mgr = self
            .checkpoint_manager
            .lock()
            .map_err(|e| anyhow::anyhow!("checkpoint lock poisoned: {}", e))?;

        let restored = mgr.undo_all_latest()?;
        Ok(restored)
    }

    /// Returns a reference to the permission checker.
    pub fn permission_checker(&self) -> &PermissionChecker {
        &self.permission_checker
    }

    /// Returns the hook runner `Arc` (used by streaming executor).
    pub(crate) fn hook_runner_arc(&self) -> Arc<claude_skills::hooks::HookRunner> {
        self.hook_runner.clone()
    }

    /// Returns the abort signal `Arc` (used by streaming executor).
    pub(crate) fn abort_signal(&self) -> Arc<AtomicBool> {
        self.abort.clone()
    }

    /// Build a [`ToolContext`] for tool execution.
    pub(crate) fn build_tool_context(&self) -> ToolContext {
        // Build skill registry with builtin + user + project skills.
        let mut registry = register_builtin_skills();

        // Load user skills from ~/.claude/skills/
        if let Ok(user_skills) = load_user_skills() {
            for skill in user_skills {
                registry.register(skill);
            }
        }

        // Load project skills from .claude/skills/
        if let Ok(project_skills) = load_project_skills(&self.config.cwd) {
            for skill in project_skills {
                registry.register(skill);
            }
        }

        ToolContext {
            cwd: self.config.cwd.clone(),
            permission_checker: self.permission_checker.clone(),
            abort_signal: self.abort.clone(),
            read_file_state: self.read_file_state.clone(),
            background_tasks: self.background_tasks.clone(),
            session_id: self.config.session_id.clone(),
            os: self.config.os.clone(),
            shell: self.config.shell.clone(),
            preferred_shell: None,
            agent_spawner: self.agent_spawner.clone(),
            subagent_manager: self.subagent_manager.clone(),
            team_name: None,
            denied_path_patterns: self.config.denied_path_patterns.clone(),
            token_saver: false,
            mcp_manager: self.mcp_manager.clone(),
            mcp_subscriptions: self.mcp_subscriptions.clone(),
            skill_registry: Some(Arc::new(registry)),
            hook_runner: self.hook_runner.clone(),
            user_question_tx: self.user_question_tx.clone(),
            live_permission_mode: self.live_permission_mode.clone(),
            plugins: self.plugins.clone(),
            background_completion_tx: self.background_completion_tx.clone(),
            background_status_tx: self.background_status_tx.clone(),
            parent_conversation_snapshot: self.parent_conversation_snapshot.lock().unwrap().clone(),
            memory_backend: self.memory_backend.clone(),
            oauth_access_token: None,
            org_uuid: None,
            api_base_url: None,
        }
    }

    /// Save a compaction summary to the memory backend (if configured).
    async fn save_compaction_to_memory(&self, label: &str, tokens_saved: u64, turn_count: u32) {
        if let Some(backend) = &self.memory_backend {
            let summary = format!(
                "{}: saved ~{} tokens at turn {}",
                label, tokens_saved, turn_count
            );
            backend
                .save_compaction_summary(&summary, &self.config.session_id)
                .await;
        }
    }

    /// Inject relevant memory context into the conversation for the current turn.
    async fn inject_memory_context(&self, conversation: &mut Conversation, turn_count: u32) {
        if let Some(ref backend) = self.memory_backend {
            // Extract the latest user message text for retrieval gating.
            let latest_user_msg = conversation
                .api_messages()
                .iter()
                .rev()
                .find(|m| matches!(m.role, claude_api::types::Role::User))
                .map(|m| m.text());

            let query_text = latest_user_msg.unwrap_or_default();
            let decision = backend.should_retrieve(&query_text).await;

            if !matches!(decision, claude_memory::RetrievalDecision::Skip { .. }) {
                let params = claude_memory::ContextParams {
                    query: if query_text.is_empty() { None } else { Some(query_text) },
                    token_budget: decision.token_budget(),
                    decision,
                    include_tasks: turn_count == 1,
                    include_sessions: turn_count == 1,
                    include_rules: false,
                    exclude_ids: vec![],
                    project_override: None,
                };

                if let Some(ctx) = backend.get_context(params).await {
                    if !ctx.markdown.is_empty() && ctx.memories_included > 0 {
                        let reminder = format!(
                            "<system-reminder>\n# Relevant Memory\n{}\n</system-reminder>",
                            ctx.markdown
                        );
                        let reminder_msg = Message::user(reminder);
                        conversation.push_synthetic(reminder_msg);

                        tracing::debug!(
                            memories = ctx.memories_included,
                            tokens = ctx.tokens_approx,
                            "injected memory context"
                        );
                    }
                }
            }
        }
    }

    /// Execute a batch of tool uses, running consecutive concurrency-safe tools
    /// in parallel and sequential tools one at a time, preserving interleaving
    /// order. For example `[Read, Edit, Read]` becomes three groups:
    /// `[Read] concurrent -> [Edit] sequential -> [Read] concurrent`.
    ///
    /// Each group is fully completed before the next group starts.
    async fn execute_tools(
        &self,
        tool_uses: &[claude_api::types::ToolUseBlock],
    ) -> Vec<claude_api::types::ContentBlock> {
        let mut ctx = self.build_tool_context();
        let mut results: Vec<claude_api::types::ContentBlock> =
            Vec::with_capacity(tool_uses.len());

        // Group consecutive tool uses by concurrency safety (indices into tool_uses).
        struct ToolGroup {
            indices: Vec<usize>,
            concurrent: bool,
        }

        let mut groups: Vec<ToolGroup> = Vec::new();
        let mut current_concurrent: Vec<usize> = Vec::new();

        for (idx, tu) in tool_uses.iter().enumerate() {
            let is_safe = self
                .tool_registry
                .get(&tu.name)
                .map(|t| t.is_concurrency_safe(&tu.input))
                .unwrap_or(false);

            if is_safe {
                current_concurrent.push(idx);
            } else {
                if !current_concurrent.is_empty() {
                    groups.push(ToolGroup {
                        indices: std::mem::take(&mut current_concurrent),
                        concurrent: true,
                    });
                }
                groups.push(ToolGroup {
                    indices: vec![idx],
                    concurrent: false,
                });
            }
        }
        if !current_concurrent.is_empty() {
            groups.push(ToolGroup {
                indices: current_concurrent,
                concurrent: true,
            });
        }

        // Process groups IN ORDER — each group completes before the next starts.
        for group in &groups {
            if self.abort.load(Ordering::Relaxed) {
                break;
            }

            if group.concurrent {
                // Run concurrency-safe tools in parallel via futures::future::join_all.
                // Each future gets its own cloned ToolContext.
                // Limit concurrency to 10 with a semaphore.
                let semaphore = Arc::new(tokio::sync::Semaphore::new(10));

                let futs: Vec<_> = group
                    .indices
                    .iter()
                    .map(|&idx| {
                        let tu = &tool_uses[idx];
                        let sem = semaphore.clone();
                        async move {
                            let _permit = sem.acquire().await;
                            let mut task_ctx = self.build_tool_context();
                            self.execute_single_tool(tu, &mut task_ctx).await
                        }
                    })
                    .collect();

                let group_results = futures::future::join_all(futs).await;
                results.extend(group_results);
            } else {
                // Sequential: run one at a time.
                for &idx in &group.indices {
                    if self.abort.load(Ordering::Relaxed) {
                        break;
                    }
                    let tu = &tool_uses[idx];
                    let block = self.execute_single_tool(tu, &mut ctx).await;
                    results.push(block);
                }
            }
        }

        // If we aborted early, fill remaining slots with skip errors.
        while results.len() < tool_uses.len() {
            let idx = results.len();
            results.push(make_error_result(
                &tool_uses[idx].id,
                "Tool execution was skipped (aborted)",
            ));
        }

        results
    }

    /// Execute a single tool use and return an API-ready ContentBlock.
    ///
    /// Runs PreToolUse hooks before execution and PostToolUse hooks after.
    pub(crate) async fn execute_single_tool(
        &self,
        tu: &claude_api::types::ToolUseBlock,
        ctx: &mut ToolContext,
    ) -> claude_api::types::ContentBlock {
        // Check abort.
        if ctx.is_aborted() {
            return make_error_result(&tu.id, "Aborted");
        }

        // If the tool name starts with "mcp__", route directly to the MCP manager
        // instead of looking it up in the built-in tool registry.
        if tu.name.starts_with("mcp__") {
            if let Some(ref manager) = self.mcp_manager {
                let _ = self.event_tx.send(crate::events::AgentEvent::ToolUseStarted {
                    id: tu.id.clone(),
                    name: tu.name.clone(),
                    input: tu.input.clone(),
                });
                match manager.call_tool(&tu.name, tu.input.clone()).await {
                    Ok(result) => {
                        let text = serde_json::to_string_pretty(&result)
                            .unwrap_or_else(|_| result.to_string());
                        let tool_result = claude_api::types::ToolResultBlock {
                            tool_use_id: tu.id.clone(),
                            content: claude_api::types::ToolResultContent::Text(text),
                            is_error: false,
                            cache_control: None,
                            result_was_truncated: false,
                        };
                        let _ = self.event_tx.send(crate::events::AgentEvent::ToolUseCompleted {
                            id: tu.id.clone(),
                            name: tu.name.clone(),
                            result: tool_result.clone(),
                        });
                        return claude_api::types::ContentBlock::ToolResult(tool_result);
                    }
                    Err(e) => {
                        let err_msg = format!("MCP tool error: {}", e);
                        let tool_result = claude_api::types::ToolResultBlock {
                            tool_use_id: tu.id.clone(),
                            content: claude_api::types::ToolResultContent::Text(err_msg.clone()),
                            is_error: true,
                            cache_control: None,
                            result_was_truncated: false,
                        };
                        let _ = self.event_tx.send(crate::events::AgentEvent::ToolUseCompleted {
                            id: tu.id.clone(),
                            name: tu.name.clone(),
                            result: tool_result.clone(),
                        });
                        return claude_api::types::ContentBlock::ToolResult(tool_result);
                    }
                }
            } else {
                return make_error_result(
                    &tu.id,
                    &format!("MCP tool {} called but no MCP manager is configured", tu.name),
                );
            }
        }

        let tool = match self.tool_registry.get(&tu.name) {
            Some(t) => t,
            None => {
                warn!("Tool not found: {}", tu.name);
                return make_error_result(&tu.id, &format!("Tool not found: {}", tu.name));
            }
        };

        // --- PreToolUse hooks ---
        let mut tool_input = tu.input.clone();
        {
            let mut pre_env = std::collections::HashMap::new();
            pre_env.insert("TOOL_NAME".to_string(), tu.name.clone());
            pre_env.insert("TOOL_INPUT".to_string(), tool_input.to_string());

            let pre_results = self.hook_runner.run_tool_hooks(
                &HookType::PreToolUse,
                &tu.name,
                &pre_env,
            );

            // If any hook returns a blocking error, skip execution.
            for result in &pre_results {
                if let Some(ref blocking_msg) = result.blocking_error {
                    warn!(
                        "PreToolUse hook blocked tool {}: {}",
                        tu.name, blocking_msg
                    );
                    return make_error_result(
                        &tu.id,
                        &format!("Blocked by pre-tool-use hook: {blocking_msg}"),
                    );
                }
            }

            // If any hook modified the input (non-empty stdout that parses as JSON),
            // use the modified input.
            for result in &pre_results {
                if result.success {
                    let trimmed = result.stdout.trim();
                    if !trimmed.is_empty() {
                        if let Ok(modified) = serde_json::from_str::<serde_json::Value>(trimmed) {
                            if let Some(new_input) = modified.get("modifiedInput") {
                                info!("PreToolUse hook modified input for tool {}", tu.name);
                                tool_input = new_input.clone();
                            }
                        }
                    }
                }
            }
        }

        // --- Permission check ---
        {
            let input_str = serde_json::to_string(&tool_input).unwrap_or_default();

            // Read live permission mode (may have been changed mid-session via TUI).
            let live_mode = self.live_permission_mode.as_ref()
                .and_then(|m| m.lock().ok())
                .map(|m| *m);

            // Check session-level always-allow list (populated by AllowAlways responses).
            let session_allowed = self
                .session_always_allow
                .lock()
                .map(|s| s.contains(&tu.name))
                .unwrap_or(false);

            let decision = if session_allowed {
                PermissionDecision::Allow { granted_by: claude_permissions::GrantedBy::PromptPermanent }
            } else {
                // Use check_permission_with_mode so the live TUI mode override
                // is respected (auto, accept-edits, dont-ask, etc.).
                self.permission_checker.check_permission_with_mode(&tu.name, &input_str, live_mode)
            };

            match decision {
                PermissionDecision::Allow { .. } => {
                    // Allowed — proceed to execution.
                }
                PermissionDecision::Deny { reason } => {
                    warn!("Permission denied for tool {}: {}", tu.name, reason);
                    return make_error_result(
                        &tu.id,
                        &format!("Permission denied: {}", reason),
                    );
                }
                PermissionDecision::Ask { explanation } => {
                    // --- Auto mode LLM classifier ---
                    // If we're in Auto mode and the sync check returned Ask,
                    // try the two-stage LLM classifier before prompting the user.
                    let effective_mode = live_mode.unwrap_or(
                        self.permission_checker.mode(),
                    );
                    if effective_mode == claude_permissions::PermissionMode::Auto {
                        let classifier_ctx = claude_permissions::ClassifierContext {
                            tool_name: tu.name.clone(),
                            input: input_str.clone(),
                            cwd: self.config.cwd.display().to_string(),
                            recent_messages: Vec::new(),
                            is_git_repo: self.config.cwd.join(".git").exists(),
                            recently_modified_files: Vec::new(),
                            recent_tool_uses: Vec::new(),
                            session_edit_count: 0,
                        };
                        let client = self.client.clone();
                        let model = self.config.model.clone();
                        let classifier_decision = self
                            .permission_checker
                            .classifier()
                            .classify(&classifier_ctx, |prompt_text, max_tokens| {
                                let client = client.clone();
                                let model = model.clone();
                                async move {
                                    let user_msg = claude_api::request::MessageParam {
                                        role: "user".to_string(),
                                        content: vec![claude_api::types::ContentBlock::Text(
                                            claude_api::types::TextBlock {
                                                text: prompt_text,
                                                cache_control: None,
                                                citations: Vec::new(),
                                            },
                                        )],
                                    };
                                    let request = claude_api::request::MessagesRequestBuilder::new(
                                        &model,
                                        max_tokens as u64,
                                    )
                                    .message(user_msg)
                                    .build();
                                    let (_abort_tx, abort_rx) = tokio::sync::watch::channel(false);
                                    let wrapper = RetryWrapper::new(
                                        client,
                                        RetryConfig { max_retries: 1, ..Default::default() },
                                        abort_rx,
                                    );
                                    let response = wrapper.create_message(request, None).await
                                        .map_err(|e| anyhow::anyhow!("{e}"))?;
                                    // Extract text from the response.
                                    let text = response
                                        .content
                                        .iter()
                                        .filter_map(|b| {
                                            if let claude_api::types::ContentBlock::Text(tb) = b {
                                                Some(tb.text.as_str())
                                            } else {
                                                None
                                            }
                                        })
                                        .collect::<Vec<_>>()
                                        .join("");
                                    Ok(text)
                                }
                            })
                            .await;

                        match classifier_decision {
                            claude_permissions::ClassifierDecision::Allow { .. } => {
                                info!("Auto-mode classifier approved tool {}", tu.name);
                                // Fall through to execution (skip user prompt).
                            }
                            claude_permissions::ClassifierDecision::Deny { reasoning, .. } => {
                                info!(
                                    "Auto-mode classifier flagged tool {}: {}",
                                    tu.name, reasoning
                                );
                                // Fall through to prompt the user below.
                                // (Don't return — let the normal Ask flow handle it.)
                                if let Some(denied) = self.await_permission_response(&tu.id, &tu.name, &tool_input).await {
                                    return denied;
                                }
                            }
                        }
                    } else {
                    // Non-auto mode: normal Ask flow — prompt the user.
                    info!("Tool {} requires user approval: {}", tu.name, explanation);

                    {
                        let mut perm_env = std::collections::HashMap::new();
                        perm_env.insert("TOOL_NAME".to_string(), tu.name.clone());
                        perm_env.insert("TOOL_INPUT".to_string(), input_str.clone());
                        self.hook_runner.run_hooks(&HookType::PermissionRequest, &perm_env);
                    }

                    if let Some(denied) = self.await_permission_response(&tu.id, &tu.name, &tool_input).await {
                        return denied;
                    }
                } // end else (non-auto Ask flow)
                } // end if auto/else
            }
        }

        // Validate input.
        if let Err(e) = tool.validate_input(&tool_input, ctx).await {
            return make_error_result(&tu.id, &format!("Validation error: {e}"));
        }

        // --- Pre-modification checkpoint: back up the file BEFORE Edit/Write ---
        if let Some(file_path) = checkpoints::extract_file_path(&tu.name, &tool_input) {
            if file_path.exists() {
                if let Ok(mut mgr) = self.checkpoint_manager.lock() {
                    if let Err(e) = mgr.save_checkpoint(&file_path) {
                        warn!(
                            "Failed to save pre-modification checkpoint for {}: {}",
                            file_path.display(),
                            e
                        );
                    }
                }
            }
        }

        // Execute.
        let content_block = match tool.execute(tool_input, ctx).await {
            Ok(result) => {
                let tools_block = tool.format_result(&result, &tu.id);
                convert_tool_result_block(tools_block)
            }
            Err(e) => {
                error!("Tool {} execution error: {}", tu.name, e);
                let error_msg = format!("Error: {e}");

                // Fire PostToolUseFailure hook.
                {
                    let mut env = std::collections::HashMap::new();
                    env.insert("TOOL_NAME".to_string(), tu.name.clone());
                    env.insert("TOOL_ID".to_string(), tu.id.clone());
                    env.insert("TOOL_ERROR".to_string(), error_msg.clone());
                    let input = serde_json::json!({
                        "tool_name": tu.name,
                        "tool_id": tu.id,
                        "error": error_msg,
                    });
                    env.insert("HOOK_INPUT".to_string(), input.to_string());
                    self.hook_runner.run_tool_hooks(
                        &HookType::PostToolUseFailure,
                        &tu.name,
                        &env,
                    );
                }

                make_error_result(&tu.id, &error_msg)
            }
        };

        // --- PostToolUse hooks ---
        {
            let result_text = match &content_block {
                claude_api::types::ContentBlock::ToolResult(rb) => match &rb.content {
                    claude_api::types::ToolResultContent::Text(t) => t.clone(),
                    claude_api::types::ToolResultContent::Blocks(_) => {
                        serde_json::to_string(&rb.content).unwrap_or_default()
                    }
                },
                _ => String::new(),
            };

            let mut post_env = std::collections::HashMap::new();
            post_env.insert("TOOL_NAME".to_string(), tu.name.clone());
            post_env.insert("TOOL_RESULT".to_string(), result_text);

            let post_results = self.hook_runner.run_tool_hooks(
                &HookType::PostToolUse,
                &tu.name,
                &post_env,
            );

            // Fire WorktreeCreate/WorktreeRemove hooks for worktree tools.
            if tu.name == "EnterWorktree" {
                self.hook_runner.run_hooks(&HookType::WorktreeCreate, &post_env);
            } else if tu.name == "ExitWorktree" {
                self.hook_runner.run_hooks(&HookType::WorktreeRemove, &post_env);
            }

            // If any hook modifies the output, use the modified output.
            for result in &post_results {
                if result.success {
                    let trimmed = result.stdout.trim();
                    if !trimmed.is_empty() {
                        if let Ok(modified) = serde_json::from_str::<serde_json::Value>(trimmed) {
                            if let Some(new_output) = modified.get("modifiedOutput") {
                                if let Some(text) = new_output.as_str() {
                                    info!(
                                        "PostToolUse hook modified output for tool {}",
                                        tu.name
                                    );
                                    return claude_api::types::ContentBlock::ToolResult(
                                        claude_api::types::ToolResultBlock {
                                            tool_use_id: tu.id.clone(),
                                            content: claude_api::types::ToolResultContent::Text(
                                                text.to_string(),
                                            ),
                                            is_error: false,
                                            cache_control: None,
                                            result_was_truncated: false,
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }

        content_block
    }

    /// Wait for a permission response from the TUI and handle it.
    ///
    /// Returns `None` if allowed (proceed), or `Some(error_block)` if denied.
    async fn await_permission_response(
        &self,
        tool_use_id: &str,
        tool_name: &str,
        tool_input: &serde_json::Value,
    ) -> Option<claude_api::types::ContentBlock> {
        let _ = self.event_tx.send(crate::events::AgentEvent::ToolUsePermissionNeeded {
            id: tool_use_id.to_string(),
            name: tool_name.to_string(),
            input: tool_input.clone(),
        });

        let response = {
            let mut guard = self.perm_rx.lock().await;
            if let Some(ref mut rx) = *guard {
                loop {
                    match rx.recv().await {
                        Some((id, action)) if id == tool_use_id => break Some(action),
                        Some(_) => continue,
                        None => break None,
                    }
                }
            } else {
                None
            }
        };

        match response {
            Some(PermissionResponseAction::AllowOnce) => None,
            Some(PermissionResponseAction::AllowAlways) => {
                if let Ok(mut s) = self.session_always_allow.lock() {
                    s.insert(tool_name.to_string());
                }
                None
            }
            Some(PermissionResponseAction::Deny) => Some(make_error_result(
                tool_use_id,
                &format!("Permission denied by user for tool {}", tool_name),
            )),
            Some(PermissionResponseAction::DenyAlways) => Some(make_error_result(
                tool_use_id,
                &format!("Permission permanently denied by user for tool {}", tool_name),
            )),
            None => Some(make_error_result(
                tool_use_id,
                &format!("Permission denied (no response channel) for tool {}", tool_name),
            )),
        }
    }
}

/// Create an error tool result as an API ContentBlock.
fn make_error_result(tool_use_id: &str, message: &str) -> claude_api::types::ContentBlock {
    claude_api::types::ContentBlock::ToolResult(claude_api::types::ToolResultBlock {
        tool_use_id: tool_use_id.to_string(),
        content: claude_api::types::ToolResultContent::Text(message.to_string()),
        is_error: true,
        cache_control: None,
        result_was_truncated: false,
    })
}

/// Convert a `claude_tools::ToolResultBlock` into an API `ContentBlock::ToolResult`.
fn convert_tool_result_block(
    block: claude_tools::ToolResultBlock,
) -> claude_api::types::ContentBlock {
    // Convert claude_tools content blocks into API ToolResultContent.
    let content = if block.content.len() == 1 {
        // Single text block — use the simple Text variant.
        match &block.content[0] {
            claude_tools::ContentBlock::Text { text } => {
                claude_api::types::ToolResultContent::Text(text.clone())
            }
            _ => convert_blocks_to_api(&block.content),
        }
    } else if block.content.is_empty() {
        claude_api::types::ToolResultContent::Text(String::new())
    } else {
        convert_blocks_to_api(&block.content)
    };

    claude_api::types::ContentBlock::ToolResult(claude_api::types::ToolResultBlock {
        tool_use_id: block.tool_use_id,
        content,
        is_error: block.is_error,
        cache_control: None,
        result_was_truncated: false,
    })
}

/// Convert a slice of `claude_tools::ContentBlock` into `ToolResultContent::Blocks`.
fn convert_blocks_to_api(
    blocks: &[claude_tools::ContentBlock],
) -> claude_api::types::ToolResultContent {
    let api_blocks: Vec<claude_api::types::ContentBlock> = blocks
        .iter()
        .filter_map(|b| match b {
            claude_tools::ContentBlock::Text { text } => {
                Some(claude_api::types::ContentBlock::Text(
                    claude_api::types::TextBlock {
                        text: text.clone(),
                        cache_control: None,
                        citations: Vec::new(),
                    },
                ))
            }
            // Image blocks: emit a proper API image content block with base64 source.
            claude_tools::ContentBlock::Image { source } => {
                Some(claude_api::types::ContentBlock::Image(
                    claude_api::types::ImageBlock {
                        source: claude_api::types::ImageSource::Base64 {
                            media_type: source.media_type.clone(),
                            data: source.data.clone(),
                        },
                    },
                ))
            }
            claude_tools::ContentBlock::ToolReference { tool_name, .. } => {
                Some(claude_api::types::ContentBlock::Text(
                    claude_api::types::TextBlock {
                        text: format!("[Tool reference: {}]", tool_name),
                        cache_control: None,
                        citations: Vec::new(),
                    },
                ))
            }
        })
        .collect();
    claude_api::types::ToolResultContent::Blocks(api_blocks)
}

/// Merge usage from a single turn into the cumulative total.
fn merge_usage(total: &mut Usage, turn: &Usage) {
    total.input_tokens += turn.input_tokens;
    total.output_tokens += turn.output_tokens;
    if let Some(cache) = turn.cache_read_input_tokens {
        *total.cache_read_input_tokens.get_or_insert(0) += cache;
    }
    if let Some(cache) = turn.cache_creation_input_tokens {
        *total.cache_creation_input_tokens.get_or_insert(0) += cache;
    }
}
