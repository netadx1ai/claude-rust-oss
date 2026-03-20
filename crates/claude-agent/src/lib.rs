//! Sub-agent spawning and management.
//!
//! Sub-agents are independent agent loops with restricted tool sets and
//! isolated context. They are used for:
//! - General-purpose sub-tasks
//! - File/codebase exploration (Explore agent)
//! - Multi-step planning (Plan agent)
//! - Background tasks
//! - Worktree-isolated operations
//! - Team/swarm orchestration

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{debug, info, warn};
use uuid::Uuid;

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
    /// A teammate agent that is part of a team/swarm with message passing.
    Teammate,
}

impl SubagentKind {
    /// Get the allowed tools for this agent kind.
    pub fn allowed_tools(&self) -> Vec<&'static str> {
        match self {
            Self::General => vec![
                "Bash", "Read", "Edit", "Write", "Glob", "Grep",
                "NotebookEdit", "WebFetch", "WebSearch", "SendMessage", "ReadMessages",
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
            Self::Teammate => vec![
                "Bash", "Read", "Edit", "Write", "Glob", "Grep",
                "SendMessage", "ReadMessages",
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
            Self::Teammate => "Teammate agent (swarm member)",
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
    /// Optional name for the agent (for addressability via SendMessage).
    pub name: Option<String>,
    /// Optional team name if this agent is part of a swarm.
    pub team_name: Option<String>,
    /// Permission mode (e.g., "plan" for plan mode).
    pub mode: Option<String>,
    /// Whether to run in background (async).
    pub run_in_background: bool,
}

impl Default for SubagentConfig {
    fn default() -> Self {
        Self {
            kind: SubagentKind::General,
            prompt: String::new(),
            cwd: std::env::current_dir().unwrap_or_default(),
            model: None,
            use_worktree: false,
            max_turns: 0,
            agent_id: Uuid::new_v4().to_string(),
            name: None,
            team_name: None,
            mode: None,
            run_in_background: false,
        }
    }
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
    /// Optional name for addressability.
    pub name: Option<String>,
    /// Team name if part of a swarm.
    pub team_name: Option<String>,
    /// When the agent was started.
    pub started_at: DateTime<Utc>,
    /// When the agent completed (if finished).
    pub completed_at: Option<DateTime<Utc>>,
    /// PR URL if the agent created one (for batch operations).
    pub pr_url: Option<String>,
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

/// Progress status for a single agent in a swarm/batch operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmAgentStatus {
    /// Agent ID.
    pub agent_id: String,
    /// Agent name (if provided).
    pub name: Option<String>,
    /// Current status.
    pub status: AgentStatus,
    /// Work unit description.
    pub work_unit: String,
    /// PR URL if created.
    pub pr_url: Option<String>,
    /// Branch name in worktree.
    pub branch: Option<String>,
    /// Started timestamp.
    pub started_at: DateTime<Utc>,
    /// Completed timestamp.
    pub completed_at: Option<DateTime<Utc>>,
}

/// Overall progress for a swarm/batch operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmProgress {
    /// Team/swarm name.
    pub team_name: String,
    /// Total agents in the swarm.
    pub total: usize,
    /// Number of running agents.
    pub running: usize,
    /// Number of completed agents.
    pub completed: usize,
    /// Number of failed agents.
    pub failed: usize,
    /// Individual agent statuses.
    pub agents: Vec<SwarmAgentStatus>,
    /// When the swarm was started.
    pub started_at: DateTime<Utc>,
}

impl SwarmProgress {
    /// Create a new swarm progress tracker.
    pub fn new(team_name: String) -> Self {
        Self {
            team_name,
            total: 0,
            running: 0,
            completed: 0,
            failed: 0,
            agents: Vec::new(),
            started_at: Utc::now(),
        }
    }

    /// Format progress as a status table (JS spec style).
    pub fn format_table(&self) -> String {
        let mut output = String::new();
        output.push_str(&format!(
            "\n🐝 Swarm Progress: {} | Running: {} | Done: {} | Failed: {}\n\n",
            self.team_name, self.running, self.completed, self.failed
        ));
        output.push_str("| # | Agent | Status | Work Unit | PR |\n");
        output.push_str("|---|-------|--------|-----------|----|\n");

        for (i, agent) in self.agents.iter().enumerate() {
            let status_icon = match &agent.status {
                AgentStatus::Running => "🔄",
                AgentStatus::Completed => "✅",
                AgentStatus::Failed(_) => "❌",
                AgentStatus::Cancelled => "⏹️",
            };
            let pr_display = agent
                .pr_url
                .as_ref()
                .map(|url| url.as_str())
                .unwrap_or("--");
            let work_unit_short = if agent.work_unit.len() > 30 {
                format!("{}...", &agent.work_unit[..30])
            } else {
                agent.work_unit.clone()
            };
            let name_display = agent.name.as_deref().unwrap_or("unknown");
            output.push_str(&format!(
                "| {} | {} | {} | {} | {} |\n",
                i + 1,
                name_display,
                status_icon,
                work_unit_short,
                pr_display
            ));
        }

        output
    }
}

/// Manages all sub-agents in a session.
#[derive(Clone)]
pub struct SubagentManager {
    /// Active and completed agents by ID.
    agents: Arc<RwLock<HashMap<String, AgentHandle>>>,
    /// Team/swarm progress tracking by team name.
    teams: Arc<RwLock<HashMap<String, SwarmProgress>>>,
    /// Message queues for inter-agent communication (agent_name -> messages).
    message_queues: Arc<RwLock<HashMap<String, Vec<AgentMessage>>>>,
}

/// A message sent between agents via SendMessage tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMessage {
    /// Sender agent ID.
    pub from: String,
    /// Recipient agent name or ID.
    pub to: String,
    /// Message content.
    pub message: String,
    /// Optional short summary.
    pub summary: Option<String>,
    /// Timestamp.
    pub timestamp: DateTime<Utc>,
}

impl SubagentManager {
    /// Create a new sub-agent manager.
    pub fn new() -> Self {
        Self {
            agents: Arc::new(RwLock::new(HashMap::new())),
            teams: Arc::new(RwLock::new(HashMap::new())),
            message_queues: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Spawn a new sub-agent.
    ///
    /// Returns the agent handle. For background agents, the agent runs
    /// asynchronously and the handle can be polled for completion.
    pub async fn spawn(&self, config: SubagentConfig) -> Result<AgentHandle> {
        let agent_id = config.agent_id.clone();
        info!(
            "Spawning {} agent: {} (cwd: {}, team: {:?}, worktree: {})",
            config.kind.description(),
            agent_id,
            config.cwd.display(),
            config.team_name,
            config.use_worktree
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

        let started_at = Utc::now();

        let handle = AgentHandle {
            id: agent_id.clone(),
            kind: config.kind.clone(),
            cwd: effective_cwd.clone(),
            worktree_path: worktree_path.clone(),
            status: AgentStatus::Running,
            output: output.clone(),
            task_handle: Some(notify.clone()),
            name: config.name.clone(),
            team_name: config.team_name.clone(),
            started_at,
            completed_at: None,
            pr_url: None,
        };

        // Store the handle.
        self.agents
            .write()
            .await
            .insert(agent_id.clone(), handle.clone());

        // Register in team progress if part of a swarm.
        if let Some(ref team_name) = config.team_name {
            let mut teams = self.teams.write().await;
            let progress = teams
                .entry(team_name.clone())
                .or_insert_with(|| SwarmProgress::new(team_name.clone()));

            progress.total += 1;
            progress.running += 1;
            progress.agents.push(SwarmAgentStatus {
                agent_id: agent_id.clone(),
                name: config.name.clone(),
                status: AgentStatus::Running,
                work_unit: config.prompt.clone(),
                pr_url: None,
                branch: worktree_path.as_ref().map(|p| p.file_name().unwrap().to_string_lossy().to_string()),
                started_at,
                completed_at: None,
            });
        }

        // For background agents, spawn an async task.
        if config.run_in_background || config.kind == SubagentKind::Background {
            let agents = self.agents.clone();
            let teams = self.teams.clone();
            let output_clone = output.clone();
            let agent_id_clone = agent_id.clone();
            let worktree = worktree_path.clone();
            let team_name_clone = config.team_name.clone();
            let prompt_clone = config.prompt.clone();
            let _name_clone = config.name.clone();

            tokio::spawn(async move {
                debug!("Background agent {} starting", agent_id_clone);

                {
                    let mut out = output_clone.write().await;
                    out.push_str(&format!(
                        "Agent {} ({}) started in {}\n",
                        agent_id_clone,
                        config.kind.description(),
                        effective_cwd.display()
                    ));
                    out.push_str(&format!("Prompt: {}\n", prompt_clone));
                }

                // Simulate agent execution — in a real implementation, this would
                // create a sub-AgentLoop and run it.
                // TODO: Wire to actual AgentLoop execution

                // Mark as completed.
                {
                    let mut agents_write = agents.write().await;
                    if let Some(agent) = agents_write.get_mut(&agent_id_clone) {
                        agent.status = AgentStatus::Completed;
                        agent.completed_at = Some(Utc::now());
                    }
                }

                // Update team progress.
                if let Some(ref team_name) = team_name_clone {
                    let mut teams_write = teams.write().await;
                    if let Some(progress) = teams_write.get_mut(team_name) {
                        progress.running = progress.running.saturating_sub(1);
                        progress.completed += 1;
                        if let Some(agent_status) = progress.agents.iter_mut().find(|a| a.agent_id == agent_id_clone) {
                            agent_status.status = AgentStatus::Completed;
                            agent_status.completed_at = Some(Utc::now());
                        }
                    }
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

    /// Send a message to another agent (for SendMessage tool).
    pub async fn send_message(&self, from: &str, to: &str, message: &str, summary: Option<&str>) -> Result<()> {
        let msg = AgentMessage {
            from: from.to_string(),
            to: to.to_string(),
            message: message.to_string(),
            summary: summary.map(String::from),
            timestamp: Utc::now(),
        };

        let mut queues = self.message_queues.write().await;
        queues
            .entry(to.to_string())
            .or_insert_with(Vec::new)
            .push(msg);

        debug!("Message sent from {} to {}", from, to);
        Ok(())
    }

    /// Read messages for an agent (for ReadMessages tool).
    pub async fn read_messages(&self, recipient: &str, clear: bool) -> Result<Vec<AgentMessage>> {
        let mut queues = self.message_queues.write().await;

        let messages = queues
            .get(recipient)
            .cloned()
            .unwrap_or_default();

        if clear {
            queues.remove(recipient);
        }

        Ok(messages)
    }

    /// Get team/swarm progress.
    pub async fn get_team_progress(&self, team_name: &str) -> Option<SwarmProgress> {
        self.teams.read().await.get(team_name).cloned()
    }

    /// Get all teams.
    pub async fn list_teams(&self) -> Vec<String> {
        self.teams.read().await.keys().cloned().collect()
    }

    /// Update agent's PR URL (called when agent creates a PR).
    pub async fn update_agent_pr(&self, agent_id: &str, pr_url: String) -> Result<()> {
        let mut agents = self.agents.write().await;
        let agent = agents
            .get_mut(agent_id)
            .context(format!("Agent {} not found", agent_id))?;

        agent.pr_url = Some(pr_url.clone());

        // Also update team progress if agent is part of a team.
        if let Some(ref team_name) = agent.team_name {
            let mut teams = self.teams.write().await;
            if let Some(progress) = teams.get_mut(team_name) {
                if let Some(agent_status) = progress.agents.iter_mut().find(|a| a.agent_id == agent_id) {
                    agent_status.pr_url = Some(pr_url);
                }
            }
        }

        Ok(())
    }

    /// Get swarm summary for batch operations.
    pub async fn get_swarm_summary(&self, team_name: &str) -> Result<String> {
        let progress = self
            .get_team_progress(team_name)
            .await
            .context(format!("Team {} not found", team_name))?;

        Ok(progress.format_table())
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
