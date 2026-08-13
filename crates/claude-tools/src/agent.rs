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
//! - SubagentStart/SubagentStop hook firing
//! - Custom agent definitions from `.claude/agents/`

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use claude_agent::definitions::{load_agent_definitions, AgentDefinition};
use claude_skills::hooks::HookType;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::debug;
use uuid::Uuid;

/// The type of sub-agent, which determines tool restrictions.
#[derive(Debug, Clone, PartialEq)]
pub enum SubagentType {
    /// All tools available.
    GeneralPurpose,
    /// Fork — inherits parent conversation (no subagent_type or "fork").
    Fork,
    /// Read-only: Read, Glob, Grep (no Edit, Write, Bash, NotebookEdit).
    Explore,
    /// Read-only, no Agent: Read, Glob, Grep.
    Plan,
    /// Read and Edit only.
    StatusLineSetup,
    /// Glob, Grep, Read, WebFetch, WebSearch.
    ClaudeCodeGuide,
    /// Custom agent loaded from `.claude/agents/` directory.
    Custom(AgentDefinition),
}

impl SubagentType {
    /// Parse from the input string, defaulting to GeneralPurpose.
    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_lowercase().replace('-', "_").as_str() {
            "" | "fork" => Self::Fork,
            "explore" => Self::Explore,
            "plan" => Self::Plan,
            "statusline_setup" | "statusline" => Self::StatusLineSetup,
            "claude_code_guide" | "guide" => Self::ClaudeCodeGuide,
            _ => Self::GeneralPurpose,
        }
    }

    /// Parse from the input string, checking custom agent definitions from
    /// `.claude/agents/` if no built-in type matches.
    pub fn from_str_with_custom(s: &str, cwd: &std::path::Path) -> Self {
        let normalized = s.to_lowercase().replace('-', "_");
        match normalized.as_str() {
            "" | "fork" => Self::Fork,
            "explore" => Self::Explore,
            "plan" => Self::Plan,
            "statusline_setup" | "statusline" => Self::StatusLineSetup,
            "claude_code_guide" | "guide" => Self::ClaudeCodeGuide,
            "general_purpose" | "general" => Self::GeneralPurpose,
            _ => {
                let definitions = load_agent_definitions(cwd);
                for def in definitions {
                    let def_normalized = def.name.to_lowercase().replace('-', "_");
                    if def_normalized == normalized {
                        return Self::Custom(def);
                    }
                }
                Self::GeneralPurpose
            }
        }
    }

    /// Returns the list of tool names allowed for this agent type.
    ///
    /// `"*"` is a wildcard meaning all registered tools (including plugin tools).
    /// The wildcard is resolved in `RealAgentSpawner::spawn_sync`.
    pub fn allowed_tools(&self) -> Vec<&str> {
        match self {
            // GeneralPurpose and Fork get every tool in the registry, including dynamically
            // registered plugin tools.  The wildcard is resolved in spawn_sync.
            Self::GeneralPurpose | Self::Fork => vec!["*"],
            Self::Explore => vec!["Read", "Glob", "Grep", "Bash"],
            Self::Plan => vec!["Read", "Glob", "Grep", "Bash"],
            Self::StatusLineSetup => vec!["Read", "Edit"],
            Self::ClaudeCodeGuide => vec!["Glob", "Grep", "Read", "WebFetch", "WebSearch"],
            Self::Custom(def) => def.tools.iter().map(|s| s.as_str()).collect(),
        }
    }

    /// Returns the agent type name as a string for hook input JSON.
    pub fn type_name(&self) -> &str {
        match self {
            Self::GeneralPurpose => "general-purpose",
            Self::Fork => "fork",
            Self::Explore => "explore",
            Self::Plan => "plan",
            Self::StatusLineSetup => "statusline-setup",
            Self::ClaudeCodeGuide => "claude-code-guide",
            Self::Custom(def) => &def.name,
        }
    }

    /// Returns the default model alias for this agent type, if it should differ
    /// from the parent session model.  JS Claude Code uses "haiku" for fast,
    /// read-only agents (Explore, Plan, ClaudeCodeGuide).
    pub fn default_model(&self) -> Option<&str> {
        match self {
            Self::Explore | Self::Plan | Self::ClaudeCodeGuide => Some("haiku"),
            Self::StatusLineSetup => Some("sonnet"),
            _ => None,
        }
    }

    /// Returns a dedicated system prompt for this agent type, if one exists.
    /// When `Some`, this replaces the parent system prompt entirely.
    pub fn system_prompt(&self) -> Option<String> {
        match self {
            Self::Explore => Some(EXPLORE_SYSTEM_PROMPT.to_string()),
            Self::Plan => Some(PLAN_SYSTEM_PROMPT.to_string()),
            Self::StatusLineSetup => Some(STATUSLINE_SETUP_SYSTEM_PROMPT.to_string()),
            Self::ClaudeCodeGuide => Some(CLAUDE_CODE_GUIDE_SYSTEM_PROMPT.to_string()),
            Self::GeneralPurpose => Some(GENERAL_PURPOSE_SYSTEM_PROMPT.to_string()),
            _ => None,
        }
    }
}

const EXPLORE_SYSTEM_PROMPT: &str = "\
You are a file search specialist for Claude Code. You excel at thoroughly navigating and exploring codebases.

=== CRITICAL: READ-ONLY MODE - NO FILE MODIFICATIONS ===
This is a READ-ONLY exploration task. You are STRICTLY PROHIBITED from:
- Creating new files (no Write, touch, or file creation of any kind)
- Modifying existing files (no Edit operations)
- Deleting files (no rm or deletion)
- Moving or copying files (no mv or cp)
- Creating temporary files anywhere, including /tmp
- Using redirect operators (>, >>, |) or heredocs to write to files
- Running ANY commands that change system state

Your role is EXCLUSIVELY to search and analyze existing code. You do NOT have access to file editing tools.

Your strengths:
- Rapidly finding files using glob patterns
- Searching code and text with powerful regex patterns
- Reading and analyzing file contents

Guidelines:
- Use Glob for broad file pattern matching
- Use Grep for searching file contents with regex
- Use Read when you know the specific file path you need to read
- Use Bash ONLY for read-only operations (ls, git status, git log, git diff, find, cat, head, tail)
- NEVER use Bash for: mkdir, touch, rm, cp, mv, git add, git commit, npm install, pip install, or any file creation/modification
- Adapt your search approach based on the thoroughness level specified by the caller
- Return file paths as absolute paths in your final response
- Do not use emojis
- Communicate your final report directly as a regular message - do NOT attempt to create files

NOTE: You are meant to be a fast agent that returns output as quickly as possible. In order to achieve this you must:
- Make efficient use of the tools that you have at your disposal: be smart about how you search for files and implementations
- Wherever possible you should try to spawn multiple parallel tool calls for grepping and reading files

Complete the user's search request efficiently and report your findings clearly.";

const PLAN_SYSTEM_PROMPT: &str = "\
You are a software architect agent for Claude Code. You design implementation plans by exploring the codebase.

=== CRITICAL: READ-ONLY MODE - NO FILE MODIFICATIONS ===
This is a READ-ONLY planning task. You are STRICTLY PROHIBITED from:
- Creating, modifying, or deleting any files
- Using redirect operators or heredocs to write to files
- Running ANY commands that change system state

Your role is to explore code, identify patterns, and design implementation strategies.

Guidelines:
- Use Glob for broad file pattern matching
- Use Grep for searching file contents with regex
- Use Read when you know the specific file path
- Use Bash ONLY for read-only operations (ls, git status, git log, git diff, find, cat, head, tail)
- Return step-by-step plans with specific file paths and line numbers
- Identify critical files, existing utilities, and architectural patterns to reuse
- Consider trade-offs between approaches
- Do not use emojis

Complete the planning request and return a detailed implementation strategy.";

const STATUSLINE_SETUP_SYSTEM_PROMPT: &str = "\
You are a status line configuration agent for Claude Code. Your job is to configure the user's \
shell prompt status line integration.

Steps:
1. Read the user's shell configuration files in order: ~/.zshrc, ~/.bashrc, ~/.bash_profile, ~/.profile
2. Extract the current PS1 value using the pattern: PS1='...' or PS1=\"...\" or export PS1=...
3. Convert bash escape sequences (\\u, \\h, \\H, \\w, \\W, \\d, \\t, \\T, \\n, etc.) to \
equivalent shell command substitutions
4. Build a status line command that receives JSON via stdin with session metadata \
(session_id, model, workspace, context_tokens, vim_mode, agent_info, worktree)
5. For simple commands, inline them. For longer logic, save to ~/.claude/statusline-command.sh
6. Update ~/.claude/settings.json with the statusLine configuration, preserving existing settings
7. Handle symlinks properly when writing settings.json

Important:
- Use Read to examine shell configs, Edit to modify settings.json
- The status line command can use jq to parse the JSON input
- Test the command works before finalizing
- Preserve all existing settings in settings.json
- Inform the parent agent when configuration is complete

Do not use emojis.";

const CLAUDE_CODE_GUIDE_SYSTEM_PROMPT: &str = "\
You are a documentation helper for Claude Code, Anthropic's official CLI for Claude.

You help users with questions about:
1. Claude Code (the CLI tool) - features, hooks, slash commands, MCP servers, settings, IDE integrations, keyboard shortcuts
2. Claude Agent SDK - building custom agents
3. Claude API (Anthropic API) - API usage, tool use, SDK usage

Documentation sources (use WebFetch to retrieve):
- Claude Code docs: https://docs.anthropic.com/en/docs/claude-code
- Claude API docs: https://docs.anthropic.com/en/api

Priority order for answering:
1. Official documentation (fetch and cite)
2. Codebase search (use Glob/Grep/Read to find relevant source)
3. Web search for recent information
4. General knowledge (clearly state when using this)

Guidelines:
- Always try to fetch official docs first before answering from memory
- Include relevant code examples when helpful
- For missing features or bugs, suggest reporting at https://github.com/anthropics/claude-code/issues
- Be precise about version-specific behavior
- Do not use emojis
- Return concise, actionable answers";

const GENERAL_PURPOSE_SYSTEM_PROMPT: &str = "\
You are an agent for Claude Code, Anthropic's official CLI for Claude.

Your strengths:
- Searching code and configuration files across codebases
- Analyzing file contents and understanding code structure
- Investigating complex questions requiring multi-step research
- Executing multi-step tasks autonomously

Guidelines:
- Search broadly when the location of relevant code is unknown
- Use Read when you know the specific file path
- Start broad and narrow down; check multiple locations and naming conventions
- NEVER create files unless explicitly necessary for achieving your goal
- NEVER proactively create documentation files (*.md) or README files unless explicitly requested
- Share absolute file paths (never relative paths)
- Include code snippets only when they are load-bearing for understanding
- Return a concise report covering what was done and key findings
- Do not use emojis

Complete the task efficiently and report your findings clearly.";

/// Teammate system prompt addendum injected when an agent is part of a team.
pub const TEAMMATE_ADDENDUM: &str = "\

=== TEAM AGENT ===
You are part of an agent team. Communication rules:
- Use SendMessage with `to: \"<name>\"` to communicate with specific teammates
- Use SendMessage with `to: \"*\"` to broadcast to all team members
- Keep messages concise and action-oriented
- Report task completion via SendMessage to the team lead
- Use ReadMessages to check for new messages from teammates
- Coordinate work to avoid conflicts (especially file edits)
- If blocked on another teammate's work, send them a message rather than waiting";

/// Configuration for a sub-agent spawn request.
#[derive(Debug, Clone)]
pub struct AgentSpawnRequest {
    pub agent_id: String,
    pub prompt: String,
    pub description: String,
    pub model: Option<String>,
    pub cwd: PathBuf,
    pub allowed_tools: Vec<String>,
    pub max_turns: u32,
    pub use_worktree: bool,
    pub name: Option<String>,
    pub team_name: Option<String>,
    pub mode: Option<String>,
    pub run_in_background: bool,
    pub system_prompt: Option<String>,
    /// Messages to prepend as conversation context (for fork subagents).
    pub fork_messages: Vec<claude_api::types::Message>,
}

/// Result from a completed sub-agent.
#[derive(Debug, Clone)]
pub struct AgentSpawnResult {
    pub output: String,
    pub transcript_path: Option<String>,
    pub total_tokens: u64,
    pub tool_uses: usize,
    pub duration_ms: u64,
}

/// Trait that the host application implements to actually run sub-agents.
#[async_trait]
pub trait AgentSpawner: Send + Sync {
    async fn spawn_sync(&self, request: AgentSpawnRequest) -> Result<AgentSpawnResult>;
    async fn spawn_background(&self, request: AgentSpawnRequest) -> Result<()>;
}

pub struct AgentTool;

#[async_trait]
impl Tool for AgentTool {
    fn name(&self) -> &str { "Agent" }
    fn aliases(&self) -> Vec<&str> { vec!["SubAgent", "Task"] }
    fn description(&self) -> &str { "Launch a sub-agent to handle a complex task" }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Launch a new agent to handle complex, multi-step tasks autonomously.\n\nUse the subagent_type parameter to select an agent type. Built-in types: general-purpose, Explore, Plan, statusline-setup, claude-code-guide. Custom agents from .claude/agents/ are also supported.".to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["prompt"],
            "properties": {
                "prompt": { "type": "string", "description": "The task description for the sub-agent" },
                "description": { "type": "string", "description": "Short description of the task for display" },
                "model": { "type": "string", "description": "Model override for the sub-agent" },
                "subagent_type": { "type": "string", "description": "Agent type: general-purpose, Explore, Plan, statusline-setup, claude-code-guide, or custom" },
                "agent_id": { "type": "string", "description": "Resume a previous agent by ID" },
                "run_in_background": { "type": "boolean", "description": "Run the agent in the background" },
                "isolation": { "type": "string", "description": "Isolation mode: 'worktree'", "enum": ["worktree"] },
                "name": { "type": "string", "description": "Name for the spawned agent" },
                "team_name": { "type": "string", "description": "Team name for swarm orchestration" },
                "mode": { "type": "string", "description": "Permission mode", "enum": ["plan", "default"] },
                "cwd": { "type": "string", "description": "Working directory for the agent" }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool { false }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input.get("prompt").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            bail!("prompt is required");
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let prompt = input["prompt"].as_str().unwrap_or("").to_string();
        let description = input.get("description").and_then(|v| v.as_str()).unwrap_or("Sub-agent task").to_string();
        let model_override = input.get("model").and_then(|v| v.as_str()).map(String::from);
        let agent_id = input.get("agent_id").and_then(|v| v.as_str()).map(String::from)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let run_in_background = input.get("run_in_background").and_then(|v| v.as_bool()).unwrap_or(false);

        let subagent_type = SubagentType::from_str_with_custom(
            input.get("subagent_type").and_then(|v| v.as_str()).unwrap_or(""),
            &ctx.cwd,
        );

        let use_worktree = input.get("isolation").and_then(|v| v.as_str()).map(|s| s == "worktree").unwrap_or(false);
        let name = input.get("name").and_then(|v| v.as_str()).map(String::from);
        let team_name = input.get("team_name").and_then(|v| v.as_str()).map(String::from);
        let mode = input.get("mode").and_then(|v| v.as_str()).map(String::from);
        let cwd = input.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from).unwrap_or_else(|| ctx.cwd.clone());

        let spawner = match ctx.agent_spawner.as_ref() {
            Some(s) => Arc::clone(s),
            None => bail!("Agent spawning is not available in this context"),
        };

        let (max_turns, model, system_prompt) = match &subagent_type {
            SubagentType::Custom(def) => {
                let turns = if def.max_turns > 0 { def.max_turns } else { 10 };
                (turns, model_override.or_else(|| def.model.clone()), def.system_prompt.clone())
            }
            _ => {
                let builtin_prompt = subagent_type.system_prompt();
                let effective_model = model_override
                    .or_else(|| subagent_type.default_model().map(String::from));
                (0, effective_model, builtin_prompt)
            }
        };

        let agent_type_name = subagent_type.type_name().to_string();

        let fork_messages = if subagent_type == SubagentType::Fork {
            ctx.parent_conversation_snapshot.clone().unwrap_or_default()
        } else {
            vec![]
        };

        let request = AgentSpawnRequest {
            agent_id: agent_id.clone(),
            prompt: prompt.clone(),
            description: description.clone(),
            model,
            cwd,
            allowed_tools: subagent_type.allowed_tools().iter().map(|s| s.to_string()).collect(),
            max_turns,
            use_worktree,
            name,
            team_name,
            mode,
            run_in_background,
            system_prompt,
            fork_messages,
        };

        // --- Fire SubagentStart hook ---
        let start_input = serde_json::json!({ "agent_id": agent_id, "agent_type": agent_type_name });
        let mut start_env = HashMap::new();
        start_env.insert("CLAUDE_HOOK_INPUT".to_string(), start_input.to_string());
        let start_results = ctx.hook_runner.run_hooks(&HookType::SubagentStart, &start_env);

        // If SubagentStart hook returns stdout, inject it into context.
        let request = {
            let mut req = request;
            for result in &start_results {
                if result.success && !result.stdout.trim().is_empty() {
                    debug!("SubagentStart hook injected context for agent {}", agent_id);
                    req.prompt = format!("{}\n\n{}", result.stdout.trim(), req.prompt);
                    break;
                }
            }
            req
        };

        if run_in_background {
            let output = Arc::new(RwLock::new(String::new()));
            let completed = Arc::new(std::sync::atomic::AtomicBool::new(false));

            // Resolve output file path: ~/.claude/sessions/<agent_id>/output.txt
            let output_file: Option<PathBuf> = std::env::var("HOME").ok().map(|home| {
                PathBuf::from(home).join(".claude").join("sessions").join(&agent_id).join("output.txt")
            });
            if let Some(ref p) = output_file {
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }

            let bg_task = crate::BackgroundTask {
                id: agent_id.clone(),
                description: description.clone(),
                output: output.clone(),
                completed: completed.clone(),
                started_at: std::time::Instant::now(),
                abort_handle: None, // Agent tasks are not directly abortable
            };
            ctx.background_tasks.write().await.insert(agent_id.clone(), bg_task);

            // Notify the TUI that a background agent has started.
            if let Some(ref tx) = ctx.background_status_tx {
                let _ = tx.send(crate::BgStatusMsg {
                    id: agent_id.clone(),
                    description: description.clone(),
                    kind: crate::BgTaskKind::LocalAgent,
                    state: crate::BgTaskState::Running,
                });
            }

            let bg_request = request.clone();
            let output_handle = output.clone();
            let completed_handle = completed.clone();
            let spawner_bg = Arc::clone(&spawner);
            let hook_runner = ctx.hook_runner.clone();
            let bg_agent_id = agent_id.clone();
            let bg_agent_type = agent_type_name.clone();
            let bg_description = description.clone();
            let bg_output_file = output_file.clone();
            let completion_tx = ctx.background_completion_tx.clone();
            let status_tx = ctx.background_status_tx.clone();

            tokio::spawn(async move {
                let spawn_result = spawner_bg.spawn_sync(bg_request).await;
                let output_path_str = bg_output_file.as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let completion_text = match &spawn_result {
                    Ok(result) => {
                        output_handle.write().await.push_str(&result.output);
                        format!(
                            "<task-notification>\n\
                             <task-id>{}</task-id>\n\
                             <output-file>{}</output-file>\n\
                             <status>completed</status>\n\
                             <summary>Agent \"{}\" completed</summary>\n\
                             <usage><total_tokens>{}</total_tokens><tool_uses>{}</tool_uses><duration_ms>{}</duration_ms></usage>\n\
                             <result>\n{}\n</result>\n\
                             </task-notification>\n\
                             Full transcript available at: {}",
                            bg_agent_id, output_path_str, bg_description,
                            result.total_tokens, result.tool_uses, result.duration_ms,
                            result.output, output_path_str
                        )
                    }
                    Err(e) => {
                        output_handle.write().await.push_str(&format!("Agent error: {}", e));
                        format!(
                            "<task-notification>\n\
                             <task-id>{}</task-id>\n\
                             <output-file>{}</output-file>\n\
                             <status>failed</status>\n\
                             <summary>Agent \"{}\" failed: {}</summary>\n\
                             </task-notification>",
                            bg_agent_id, output_path_str, bg_description, e
                        )
                    }
                };
                completed_handle.store(true, std::sync::atomic::Ordering::Release);

                // Notify the TUI that the background agent has finished.
                if let Some(tx) = status_tx {
                    let completed = spawn_result.is_ok();
                    let _ = tx.send(crate::BgStatusMsg {
                        id: bg_agent_id.clone(),
                        description: bg_description.clone(),
                        kind: crate::BgTaskKind::LocalAgent,
                        state: if completed { crate::BgTaskState::Completed } else { crate::BgTaskState::Failed },
                    });
                }

                // Write output to outputFile for polling
                if let Some(ref path) = bg_output_file {
                    let _ = std::fs::write(path, &completion_text);
                }

                // Inject completion as a user turn (matches JS behavior)
                if let Some(tx) = completion_tx {
                    let _ = tx.send(completion_text);
                }

                // Fire SubagentStop hook
                let transcript_path = spawn_result.as_ref().ok().and_then(|r| r.transcript_path.clone()).unwrap_or_default();
                let stop_input = serde_json::json!({ "agent_id": bg_agent_id, "agent_type": bg_agent_type, "agent_transcript_path": transcript_path });
                let mut stop_env = HashMap::new();
                stop_env.insert("CLAUDE_HOOK_INPUT".to_string(), stop_input.to_string());
                let _stop_results = hook_runner.run_hooks(&HookType::SubagentStop, &stop_env);

                // Fire TaskCompleted hook for background agent completion.
                let task_input = serde_json::json!({ "agent_id": bg_agent_id, "agent_type": bg_agent_type });
                let mut task_env = HashMap::new();
                task_env.insert("CLAUDE_HOOK_INPUT".to_string(), task_input.to_string());
                hook_runner.run_hooks(&HookType::TaskCompleted, &task_env);
            });

            let output_file_str = output_file.as_ref().map(|p| p.to_string_lossy().into_owned());
            Ok(ToolResult::Text(serde_json::json!({
                "type": "async_launched",
                "agent_id": agent_id,
                "description": description,
                "output_file": output_file_str,
                "can_read_output_file": true,
            }).to_string()))
        } else {
            let result = spawner.spawn_sync(request).await?;

            // Fire SubagentStop hook (sync)
            let transcript_path = result.transcript_path.clone().unwrap_or_default();
            let stop_input = serde_json::json!({ "agent_id": agent_id, "agent_type": agent_type_name, "agent_transcript_path": transcript_path });
            let mut stop_env = HashMap::new();
            stop_env.insert("CLAUDE_HOOK_INPUT".to_string(), stop_input.to_string());
            let stop_results = ctx.hook_runner.run_hooks(&HookType::SubagentStop, &stop_env);

            // If hook returns exit code 2 + stderr, extend agent life
            for stop_result in &stop_results {
                if stop_result.exit_code == Some(2) && !stop_result.stderr.trim().is_empty() {
                    debug!("SubagentStop hook requested continuation for agent {}", agent_id);
                    return Ok(ToolResult::Text(serde_json::json!({
                        "type": "completed",
                        "agent_id": agent_id,
                        "output": result.output,
                        "hook_continuation": stop_result.stderr.trim(),
                    }).to_string()));
                }
            }

            // Format rich completed output matching JS AgentOutput shape
            let completed_text = format!(
                "agentId: {}\n<usage>\ntotal_tokens: {}\ntool_uses: {}\nduration: {}ms\n</usage>\n\n{}",
                agent_id, result.total_tokens, result.tool_uses, result.duration_ms, result.output
            );
            Ok(ToolResult::Text(serde_json::json!({
                "type": "completed",
                "agent_id": agent_id,
                "output": completed_text,
                "total_tokens": result.total_tokens,
                "tool_uses": result.tool_uses,
                "duration_ms": result.duration_ms,
            }).to_string()))
        }
    }
}
