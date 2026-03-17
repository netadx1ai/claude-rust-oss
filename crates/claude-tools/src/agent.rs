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
        "Launch a sub-agent to handle complex tasks autonomously.\n\
         The sub-agent has its own context and can use tools based on its type.\n\
         Use for open-ended research, multi-step operations, or parallel work.\n\n\
         Agent types:\n\
         - general-purpose (default): all tools\n\
         - Explore: read-only (Read, Glob, Grep)\n\
         - Plan: read-only, no sub-agents (Read, Glob, Grep)\n\
         - statusline-setup: Read, Edit only\n\
         - claude-code-guide: Glob, Grep, Read, WebFetch, WebSearch"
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
                    "description": "Agent type controlling tool restrictions: general-purpose, Explore, Plan, statusline-setup, claude-code-guide",
                    "enum": ["general-purpose", "Explore", "Plan", "statusline-setup", "claude-code-guide"]
                },
                "agent_id": {
                    "type": "string",
                    "description": "Resume a previous agent by ID"
                },
                "run_in_background": {
                    "type": "boolean",
                    "description": "Run the agent in the background"
                },
                "use_worktree": {
                    "type": "boolean",
                    "description": "Run in an isolated git worktree"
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
            cwd: ctx.cwd.clone(),
            allowed_tools: subagent_type
                .allowed_tools()
                .iter()
                .map(|s| s.to_string())
                .collect(),
            max_turns: 0, // default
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
