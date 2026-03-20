//! AgentTool — sub-agent spawning.
//!
//! Features:
//! - Sub-agent spawning (delegates to core agent loop via AgentSpawner trait)
//! - Input validation (description, prompt required)
//! - Model override
//! - Resume by agent ID
//! - Background execution (returns async_launched)
//! - Worktree isolation flag
//! - Tool restrictions by subagent_type
//! - Output formatting (completed/async_launched)

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;

/// The type of sub-agent, which determines tool restrictions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubagentType {
    /// All tools available.
    GeneralPurpose,
    /// Read-only: Read, Glob, Grep (no Edit, Write, Bash, NotebookEdit).
    Explore,
    /// Read-only, no Agent: Read, Glob, Grep.
    Plan,
    /// Read and Edit only.
    StatusLineSetup,
    /// Glob, Grep, Read, WebFetch, WebSearch.
    ClaudeCodeGuide,
}

impl SubagentType {
    /// Parse from the input string, defaulting to GeneralPurpose.
    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_lowercase().replace('-', "_").as_str() {
            "explore" => Self::Explore,
            "plan" => Self::Plan,
            "statusline_setup" | "statusline" => Self::StatusLineSetup,
            "claude_code_guide" | "guide" => Self::ClaudeCodeGuide,
            _ => Self::GeneralPurpose,
        }
    }

    /// Returns the list of tool names allowed for this agent type.
    pub fn allowed_tools(&self) -> Vec<&'static str> {
        match self {
            Self::GeneralPurpose => vec![
                "Bash", "Read", "Edit", "Write", "Glob", "Grep",
                "NotebookEdit", "WebFetch", "WebSearch", "Agent",
            ],
            Self::Explore => vec!["Read", "Glob", "Grep"],
            Self::Plan => vec!["Read", "Glob", "Grep"],
            Self::StatusLineSetup => vec!["Read", "Edit"],
            Self::ClaudeCodeGuide => vec!["Glob", "Grep", "Read", "WebFetch", "WebSearch"],
        }
    }
}

/// Configuration for a sub-agent spawn request.
#[derive(Debug, Clone)]
pub struct AgentSpawnRequest {
    /// Unique agent ID.
    pub agent_id: String,
    /// The prompt/task for the sub-agent.
    pub prompt: String,
    /// Short description for display.
    pub description: String,
    /// Model override (None = use parent's model).
    pub model: Option<String>,
    /// Working directory.
    pub cwd: PathBuf,
    /// Which tools the sub-agent may use.
    pub allowed_tools: Vec<String>,
    /// Maximum turns (0 = default).
    pub max_turns: u32,
    /// Whether to use git worktree isolation.
    pub use_worktree: bool,
    /// Optional name for addressability via SendMessage.
    pub name: Option<String>,
    /// Team name for swarm orchestration.
    pub team_name: Option<String>,
    /// Permission mode (e.g., "plan").
    pub mode: Option<String>,
    /// Whether to run in background.
    pub run_in_background: bool,
}

/// Result from a completed sub-agent.
#[derive(Debug, Clone)]
pub struct AgentSpawnResult {
    /// The agent's final text output.
    pub output: String,
}

/// Trait that the host application implements to actually run sub-agents.
///
/// This lives in `claude-tools` so the Agent tool can call it without depending
/// on `claude-core`. The implementation in the host wires it to a real
/// `AgentLoop`.
#[async_trait]
pub trait AgentSpawner: Send + Sync {
    /// Run a sub-agent synchronously and return its output.
    async fn spawn_sync(&self, request: AgentSpawnRequest) -> Result<AgentSpawnResult>;

    /// Spawn a sub-agent in the background. The implementation should write
    /// output to a location that `TaskOutput` can read (via `BackgroundTask`).
    /// Returns immediately.
    async fn spawn_background(&self, request: AgentSpawnRequest) -> Result<()>;
}

pub struct AgentTool;

#[async_trait]
impl Tool for AgentTool {
    fn name(&self) -> &str {
        "Agent"
    }

    fn aliases(&self) -> Vec<&str> {
        vec!["SubAgent", "Task"]
    }

    fn description(&self) -> &str {
        "Launch a sub-agent to handle a complex task"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Launch a new agent to handle complex, multi-step tasks autonomously.

The Agent tool launches specialized agents (subprocesses) that autonomously handle complex tasks. Each agent type has specific capabilities and tools available to it.

Available agent types and the tools they have access to:
- general-purpose: General-purpose agent for researching complex questions, searching for code, and executing multi-step tasks. When you are searching for a keyword or file and are not confident that you will find the right match in the first few tries use this agent to perform the search for you. (Tools: *)
- statusline-setup: Use this agent to configure the user's Claude Code status line setting. (Tools: Read, Edit)
- Explore: Fast agent specialized for exploring codebases. Use this when you need to quickly find files by patterns (eg. "src/components/**/*.tsx"), search code for keywords (eg. "API endpoints"), or answer questions about the codebase (eg. "how do API endpoints work?"). When calling this agent, specify the desired thoroughness level: "quick" for basic searches, "medium" for moderate exploration, or "very thorough" for comprehensive analysis across multiple locations and naming conventions. (Tools: All tools except Agent, ExitPlanMode, Edit, Write, NotebookEdit)
- Plan: Software architect agent for designing implementation plans. Use this when you need to plan the implementation strategy for a task. Returns step-by-step plans, identifies critical files, and considers architectural trade-offs. (Tools: All tools except Agent, ExitPlanMode, Edit, Write, NotebookEdit)
- claude-code-guide: Use this agent when the user asks questions ("Can Claude...", "Does Claude...", "How do I...") about: (1) Claude Code (the CLI tool) - features, hooks, slash commands, MCP servers, settings, IDE integrations, keyboard shortcuts; (2) Claude Agent SDK - building custom agents; (3) Claude API (formerly Anthropic API) - API usage, tool use, Anthropic SDK usage. **IMPORTANT:** Before spawning a new agent, check if there is already a running or recently completed claude-code-guide agent that you can resume using the "resume" parameter. (Tools: Glob, Grep, Read, WebFetch, WebSearch)

When using the Agent tool, specify a subagent_type parameter to select which agent type to use. If omitted, the general-purpose agent is used.

When NOT to use the Agent tool:
- If you want to read a specific file path, use the Read tool or the Glob tool instead of the Agent tool, to find the match more quickly
- If you are searching for a specific class definition like "class Foo", use the Glob tool instead, to find the match more quickly
- If you are searching for code within a specific file or set of 2-3 files, use the Read tool instead of the Agent tool, to find the match more quickly
- Other tasks that are not related to the agent descriptions above


Usage notes:
- Always include a short description (3-5 words) summarizing what the agent will do
- Launch multiple agents concurrently whenever possible, to maximize performance; to do that, use a single message with multiple tool uses
- When the agent is done, it will return a single message back to you. The result returned by the agent is not visible to the user. To show the user the result, you should send a text message back to the user with a concise summary of the result.
- You can optionally run agents in the background using the run_in_background parameter. When an agent runs in the background, you will be automatically notified when it completes — do NOT sleep, poll, or proactively check on its progress. Continue with other work or respond to the user instead.
- **Foreground vs background**: Use foreground (default) when you need the agent's results before you can proceed — e.g., research agents whose findings inform your next steps. Use background when you have genuinely independent work to do in parallel.
- Agents can be resumed using the `resume` parameter by passing the agent ID from a previous invocation. When resumed, the agent continues with its full previous context preserved. When NOT resuming, each invocation starts fresh and you should provide a detailed task description with all necessary context.
- When the agent is done, it will return a single message back to you along with its agent ID. You can use this ID to resume the agent later if needed for follow-up work.
- Provide clear, detailed prompts so the agent can work autonomously and return exactly the information you need.
- The agent's outputs should generally be trusted
- Clearly tell the agent whether you expect it to write code or just to do research (search, file reads, web fetches, etc.), since it is not aware of the user's intent
- If the agent description mentions that it should be used proactively, then you should try your best to use it without the user having to ask for it first. Use your judgement.
- If the user specifies that they want you to run agents "in parallel", you MUST send a single message with multiple Agent tool use content blocks.
- You can optionally set `isolation: "worktree"` to run the agent in a temporary git worktree, giving it an isolated copy of the repository. The worktree is automatically cleaned up if the agent makes no changes; if changes are made, the worktree path and branch are returned in the result."#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["prompt"],
            "properties": {
                "prompt": {
                    "type": "string",
                    "description": "The task description for the sub-agent"
                },
                "description": {
                    "type": "string",
                    "description": "Short description of the task for display"
                },
                "model": {
                    "type": "string",
                    "description": "Model override for the sub-agent"
                },
                "subagent_type": {
                    "type": "string",
                    "description": "Agent type controlling tool restrictions: general-purpose, Explore, Plan, statusline-setup, claude-code-guide, teammate",
                    "enum": ["general-purpose", "Explore", "Plan", "statusline-setup", "claude-code-guide", "teammate"]
                },
                "agent_id": {
                    "type": "string",
                    "description": "Resume a previous agent by ID"
                },
                "run_in_background": {
                    "type": "boolean",
                    "description": "Run the agent in the background"
                },
                "isolation": {
                    "type": "string",
                    "description": "Isolation mode: 'worktree' for git worktree isolation",
                    "enum": ["worktree"]
                },
                "name": {
                    "type": "string",
                    "description": "Name for the spawned agent. Makes it addressable via SendMessage({to: name})"
                },
                "team_name": {
                    "type": "string",
                    "description": "Team name for spawning (swarm orchestration)"
                },
                "mode": {
                    "type": "string",
                    "description": "Permission mode (e.g., 'plan')",
                    "enum": ["plan", "default"]
                },
                "cwd": {
                    "type": "string",
                    "description": "Working directory for the agent"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let prompt = input
            .get("prompt")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if prompt.is_empty() {
            bail!("prompt is required");
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let prompt = input["prompt"].as_str().unwrap_or("").to_string();
        let description = input
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("Sub-agent task")
            .to_string();
        let model = input.get("model").and_then(|v| v.as_str()).map(String::from);
        let agent_id = input
            .get("agent_id")
            .and_then(|v| v.as_str())
            .map(String::from)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let run_in_background = input
            .get("run_in_background")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let subagent_type = SubagentType::from_str_lossy(
            input
                .get("subagent_type")
                .and_then(|v| v.as_str())
                .unwrap_or("general-purpose"),
        );
        let use_worktree = input
            .get("isolation")
            .and_then(|v| v.as_str())
            .map(|s| s == "worktree")
            .unwrap_or(false);
        let name = input.get("name").and_then(|v| v.as_str()).map(String::from);
        let team_name = input.get("team_name").and_then(|v| v.as_str()).map(String::from);
        let mode = input.get("mode").and_then(|v| v.as_str()).map(String::from);
        let cwd = input
            .get("cwd")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .unwrap_or_else(|| ctx.cwd.clone());

        // Verify that a spawner is available.
        let spawner = match ctx.agent_spawner.as_ref() {
            Some(s) => Arc::clone(s),
            None => {
                bail!("Agent spawning is not available in this context");
            }
        };

        let request = AgentSpawnRequest {
            agent_id: agent_id.clone(),
            prompt: prompt.clone(),
            description: description.clone(),
            model,
            cwd: cwd.clone(),
            allowed_tools: subagent_type
                .allowed_tools()
                .iter()
                .map(|s| s.to_string())
                .collect(),
            max_turns: 0, // default
            use_worktree,
            name,
            team_name,
            mode,
            run_in_background,
        };

        if run_in_background {
            // Register a BackgroundTask so TaskOutput can poll it.
            let output = Arc::new(RwLock::new(String::new()));
            let completed = Arc::new(std::sync::atomic::AtomicBool::new(false));

            let bg_task = crate::BackgroundTask {
                id: agent_id.clone(),
                description: description.clone(),
                output: output.clone(),
                completed: completed.clone(),
            };

            ctx.background_tasks
                .write()
                .await
                .insert(agent_id.clone(), bg_task);

            // Spawn the background agent. The spawner implementation is
            // responsible for writing output into the BackgroundTask entry
            // via the shared `output` and `completed` handles.
            let bg_request = request.clone();
            let output_handle = output.clone();
            let completed_handle = completed.clone();
            let spawner_bg = Arc::clone(&spawner);

            tokio::spawn(async move {
                match spawner_bg.spawn_sync(bg_request).await {
                    Ok(result) => {
                        let mut out = output_handle.write().await;
                        out.push_str(&result.output);
                    }
                    Err(e) => {
                        let mut out = output_handle.write().await;
                        out.push_str(&format!("Agent error: {}", e));
                    }
                }
                completed_handle.store(true, std::sync::atomic::Ordering::Release);
            });

            Ok(ToolResult::Text(
                serde_json::json!({
                    "type": "async_launched",
                    "agent_id": agent_id,
                    "description": description,
                })
                .to_string(),
            ))
        } else {
            // Synchronous: run the sub-agent and wait for it to finish.
            let result = spawner.spawn_sync(request).await?;

            Ok(ToolResult::Text(
                serde_json::json!({
                    "type": "completed",
                    "agent_id": agent_id,
                    "output": result.output,
                })
                .to_string(),
            ))
        }
    }
}
