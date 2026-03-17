//! Sub-agent spawning and management.
//!
//! Sub-agents are independent agent loops with restricted tool sets and
//! isolated context. They are used for:
//! - General-purpose sub-tasks
//! - File/codebase exploration (Explore agent)
//! - Multi-step planning (Plan agent)
//! - Background tasks
//! - Worktree-isolated operations

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

/// The kind of sub-agent to spawn.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SubagentKind {
    /// A general-purpose agent with most tools available.
    General,
    /// An exploration agent (read-only tools: Read, Glob, Grep, Bash with restrictions).
    Explore,
    /// A planning agent that produces a structured plan.
    Plan,
    /// A background agent that runs asynchronously and writes output to a file.
    Background,
    /// An agent that sets up the status line display.
    StatusLineSetup,
    /// A guide agent for Claude Code onboarding.
    ClaudeCodeGuide,
}

impl SubagentKind {
    /// Get the allowed tools for this agent kind.
    pub fn allowed_tools(&self) -> Vec<&'static str> {
        match self {
            Self::General => vec![
                "Bash", "Read", "Edit", "Write", "Glob", "Grep",
                "NotebookEdit", "WebFetch", "WebSearch",
            ],
            Self::Explore => vec![
                "Read", "Glob", "Grep", "Bash",
            ],
            Self::Plan => vec![
                "Read", "Glob", "Grep", "Bash", "TodoWrite",
            ],
            Self::Background => vec![
                "Bash", "Read", "Edit", "Write", "Glob", "Grep",
            ],
            Self::StatusLineSetup => vec![
                "Bash", "Read", "Glob",
            ],
            Self::ClaudeCodeGuide => vec![
                "Read", "Glob", "Grep",
            ],
        }
    }

    /// Get a description of this agent kind.
    pub fn description(&self) -> &'static str {
        match self {
            Self::General => "General-purpose sub-agent",
            Self::Explore => "Exploration agent (read-only)",
            Self::Plan => "Planning agent",
            Self::Background => "Background task agent",
            Self::StatusLineSetup => "Status line setup agent",
            Self::ClaudeCodeGuide => "Claude Code guide agent",
        }
    }
}

/// Configuration for spawning a sub-agent.
#[derive(Debug, Clone)]
pub struct SubagentConfig {
    /// The kind of agent to spawn.
    pub kind: SubagentKind,
    /// The initial prompt/instructions.
    pub prompt: String,
    /// The working directory for the agent.
    pub cwd: PathBuf,
    /// The model to use (defaults to the parent's model).
    pub model: Option<String>,
    /// Whether to isolate in a git worktree.
    pub use_worktree: bool,
    /// Maximum number of turns before stopping.
    pub max_turns: u32,
    /// A unique identifier for this agent.
    pub agent_id: String,
}

/// Handle to a running or completed sub-agent.
#[derive(Debug, Clone)]
pub struct AgentHandle {
    /// The agent's unique identifier.
    pub id: String,
    /// The kind of agent.
    pub kind: SubagentKind,
    /// The agent's working directory.
    pub cwd: PathBuf,
    /// The worktree path, if the agent is running in a worktree.
    pub worktree_path: Option<PathBuf>,
    /// The current status of the agent.
    pub status: AgentStatus,
    /// The output produced by the agent (accumulated text).
    pub output: Arc<RwLock<String>>,
    /// The task handle for background agents — used to wait for completion.
    pub task_handle: Option<Arc<tokio::sync::Notify>>,
}

/// The status of a sub-agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentStatus {
    /// The agent is running.
    Running,
    /// The agent completed successfully.
    Completed,
    /// The agent encountered an error.
    Failed(String),
    /// The agent was cancelled.
    Cancelled,
}

/// Manages all sub-agents in a session.
#[derive(Clone)]
pub struct SubagentManager {
    /// Active and completed agents by ID.
    agents: Arc<RwLock<HashMap<String, AgentHandle>>>,
}

impl SubagentManager {
    /// Create a new sub-agent manager.
    pub fn new() -> Self {
        Self {
            agents: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Spawn a new sub-agent.
    ///
    /// Returns the agent handle. For background agents, the agent runs
    /// asynchronously and the handle can be polled for completion.
    pub async fn spawn(&self, config: SubagentConfig) -> Result<AgentHandle> {
        let agent_id = config.agent_id.clone();
        info!(
            "Spawning {} agent: {} (cwd: {})",
            config.kind.description(),
            agent_id,
            config.cwd.display()
        );

        // Set up worktree if requested.
        let worktree_path = if config.use_worktree {
            Some(setup_worktree(&config.cwd, &agent_id).await?)
        } else {
            None
        };

        let effective_cwd = worktree_path.as_ref().unwrap_or(&config.cwd).clone();

        let output = Arc::new(RwLock::new(String::new()));
        let notify = Arc::new(tokio::sync::Notify::new());

        let handle = AgentHandle {
            id: agent_id.clone(),
            kind: config.kind.clone(),
            cwd: effective_cwd,
            worktree_path: worktree_path.clone(),
            status: AgentStatus::Running,
            output: output.clone(),
            task_handle: Some(notify.clone()),
        };

        // Store the handle.
        self.agents
            .write()
            .await
            .insert(agent_id.clone(), handle.clone());

        // For background agents, spawn an async task.
        if config.kind == SubagentKind::Background {
            let agents = self.agents.clone();
            let output_clone = output.clone();
            let agent_id_clone = agent_id.clone();
            let worktree = worktree_path.clone();

            tokio::spawn(async move {
                // Simulate agent execution — in a real implementation, this would
                // create a sub-AgentLoop and run it.
                debug!("Background agent {} starting", agent_id_clone);

                {
                    let mut out = output_clone.write().await;
                    out.push_str(&format!(
                        "Agent {} ({}) started in {}\n",
                        agent_id_clone,
                        config.kind.description(),
                        config.cwd.display()
                    ));
                    out.push_str(&format!("Prompt: {}\n", config.prompt));
                }

                // Mark as completed.
                if let Some(agent) = agents.write().await.get_mut(&agent_id_clone) {
                    agent.status = AgentStatus::Completed;
                }

                // Clean up worktree if used.
                if let Some(wt_path) = worktree {
                    if let Err(e) = cleanup_worktree(&wt_path).await {
                        warn!("Failed to clean up worktree: {}", e);
                    }
                }

                notify.notify_waiters();
            });
        }

        Ok(handle)
    }

    /// Get a handle to an existing agent by ID.
    pub async fn get(&self, agent_id: &str) -> Option<AgentHandle> {
        self.agents.read().await.get(agent_id).cloned()
    }

    /// Get the output of a completed agent.
    pub async fn get_output(&self, agent_id: &str) -> Option<String> {
        if let Some(handle) = self.agents.read().await.get(agent_id) {
            Some(handle.output.read().await.clone())
        } else {
            None
        }
    }

    /// Resume a previously suspended agent by ID.
    pub async fn resume(&self, agent_id: &str) -> Result<AgentHandle> {
        let handle = self
            .agents
            .read()
            .await
            .get(agent_id)
            .cloned()
            .context(format!("Agent not found: {}", agent_id))?;

        if handle.status != AgentStatus::Completed && handle.status != AgentStatus::Cancelled {
            anyhow::bail!("Agent {} is still running", agent_id);
        }

        Ok(handle)
    }

    /// List all agents.
    pub async fn list(&self) -> Vec<AgentHandle> {
        self.agents.read().await.values().cloned().collect()
    }

    /// Cancel a running agent.
    pub async fn cancel(&self, agent_id: &str) -> Result<()> {
        if let Some(agent) = self.agents.write().await.get_mut(agent_id) {
            if agent.status == AgentStatus::Running {
                agent.status = AgentStatus::Cancelled;
                info!("Cancelled agent {}", agent_id);
            }
        }
        Ok(())
    }
}

impl Default for SubagentManager {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for SubagentManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubagentManager").finish_non_exhaustive()
    }
}

/// Set up a git worktree for an isolated agent.
async fn setup_worktree(cwd: &PathBuf, agent_id: &str) -> Result<PathBuf> {
    let worktree_base = cwd.join(".claude").join("worktrees");
    tokio::fs::create_dir_all(&worktree_base)
        .await
        .context("Creating worktree directory")?;

    let worktree_path = worktree_base.join(agent_id);

    let output = tokio::process::Command::new("git")
        .args(["worktree", "add", "--detach"])
        .arg(&worktree_path)
        .current_dir(cwd)
        .output()
        .await
        .context("Running git worktree add")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("git worktree add failed: {}", stderr);
    }

    debug!("Created worktree at {}", worktree_path.display());
    Ok(worktree_path)
}

/// Clean up a git worktree after an agent completes.
async fn cleanup_worktree(worktree_path: &PathBuf) -> Result<()> {
    let output = tokio::process::Command::new("git")
        .args(["worktree", "remove", "--force"])
        .arg(worktree_path)
        .output()
        .await
        .context("Running git worktree remove")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        warn!("git worktree remove failed: {}", stderr);
    } else {
        debug!("Cleaned up worktree at {}", worktree_path.display());
    }

    Ok(())
}
