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
use std::sync::Arc;

use claude_api::types::{Message, Usage};
use claude_api::{
    request::{MessageParam, MessagesRequest, SystemPrompt},
    AnthropicClient, RetryConfig, RetryWrapper,
};
use claude_permissions::PermissionChecker;
use claude_skills::hooks::{HookRunner, HookType};
use claude_skills::loader::{load_project_skills, load_user_skills};
use claude_skills::registry::SkillRegistry;
use claude_tools::{ToolContext, ToolRegistry};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{error, info, warn};

use crate::attachments::{Attachments, DateChangeDetector};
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
    /// Effort level for thinking budget ("low", "medium", "high", "max").
    pub effort_level: Option<String>,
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
    client: Arc<AnthropicClient>,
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
}

impl AgentLoop {
    /// Create a new agent loop.
    pub fn new(
        config: AgentLoopConfig,
        client: Arc<AnthropicClient>,
        retry_config: RetryConfig,
        permission_checker: Arc<PermissionChecker>,
        hook_runner: Arc<HookRunner>,
        abort: Arc<AtomicBool>,
        event_tx: AgentEventSender,
        tool_registry: Arc<ToolRegistry>,
    ) -> Self {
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
        }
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

    /// Run the agent loop to completion.
    ///
    /// This is the main entry point. It takes the conversation state and runs
    /// the loop until an exit condition is met.
    pub async fn run(&self, conversation: &mut Conversation) -> AgentLoopResult {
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
            let retry = RetryWrapper::new(
                self.client.clone(),
                self.retry_config.clone(),
                abort_rx,
            );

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
                    let retry2 = RetryWrapper::new(
                        self.client.clone(),
                        self.retry_config.clone(),
                        abort_rx2,
                    );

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

                    let _ = self
                        .event_tx
                        .send(AgentEvent::TurnCompleted { turn: turn_count });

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

                    max_output_recovery_count = 0;

                    let _ = self
                        .event_tx
                        .send(AgentEvent::TurnCompleted { turn: turn_count });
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
        let mut registry = SkillRegistry::new();
        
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
            denied_path_patterns: Vec::new(),
            token_saver: false,
            mcp_manager: None,
            skill_registry: Some(Arc::new(registry)),
            user_question_tx: self.user_question_tx.clone(),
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

        // Validate input.
        if let Err(e) = tool.validate_input(&tool_input, ctx).await {
            return make_error_result(&tu.id, &format!("Validation error: {e}"));
        }

        // Execute.
        let content_block = match tool.execute(tool_input, ctx).await {
            Ok(result) => {
                let tools_block = tool.format_result(&result, &tu.id);
                convert_tool_result_block(tools_block)
            }
            Err(e) => {
                error!("Tool {} execution error: {}", tu.name, e);
                make_error_result(&tu.id, &format!("Error: {e}"))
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
}

/// Create an error tool result as an API ContentBlock.
fn make_error_result(tool_use_id: &str, message: &str) -> claude_api::types::ContentBlock {
    claude_api::types::ContentBlock::ToolResult(claude_api::types::ToolResultBlock {
        tool_use_id: tool_use_id.to_string(),
        content: claude_api::types::ToolResultContent::Text(message.to_string()),
        is_error: true,
        cache_control: None,
    })
}

/// Convert a `claude_tools::ToolResultBlock` into an API `ContentBlock::ToolResult`.
fn convert_tool_result_block(
    block: claude_tools::ToolResultBlock,
) -> claude_api::types::ContentBlock {
    // Convert claude_tools content blocks into API ToolResultContent.
    let content = if block.content.len() == 1 {
        // Single text block → use the simple Text variant.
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
