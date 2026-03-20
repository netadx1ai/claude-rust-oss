//! Sub-agent spawning and management - simplified.
//!
//! Core features:
//! - Spawn background agents with worktree isolation
//! - Team/swarm progress tracking
//! - Inter-agent message passing

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use tracing::{debug, info, warn};
use uuid::Uuid;

/// Agent kind - simplified to essential types.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SubagentKind {
    General,
    Background,
    Teammate,
}

impl SubagentKind {
    pub fn allowed_tools(&self) -> Vec<&'static str> {
        match self {
            Self::General | Self::Teammate => vec![
                "Bash", "Read", "Edit", "Write", "Glob", "Grep",
                "SendMessage", "ReadMessages",
            ],
            Self::Background => vec![
                "Bash", "Read", "Edit", "Write", "Glob", "Grep",
            ],
        }
    }
}

/// Simplified agent config.
#[derive(Debug, Clone)]
pub struct SubagentConfig {
    pub kind: SubagentKind,
    pub prompt: String,
    pub cwd: PathBuf,
    pub use_worktree: bool,
    pub agent_id: String,
    pub name: Option<String>,
    pub team_name: Option<String>,
    pub run_in_background: bool,
}

impl Default for SubagentConfig {
    fn default() -> Self {
        Self {
            kind: SubagentKind::General,
            prompt: String::new(),
            cwd: std::env::current_dir().unwrap_or_default(),
            use_worktree: false,
            agent_id: Uuid::new_v4().to_string(),
            name: None,
            team_name: None,
            run_in_background: false,
        }
    }
}

/// Agent status - simplified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentStatus {
    Running,
    Completed,
    Failed(String),
    Cancelled,
}

/// Agent handle - simplified.
#[derive(Debug, Clone)]
pub struct AgentHandle {
    pub id: String,
    pub kind: SubagentKind,
    pub cwd: PathBuf,
    pub worktree_path: Option<PathBuf>,
    pub status: AgentStatus,
    pub output: Arc<RwLock<String>>,
    pub name: Option<String>,
    pub team_name: Option<String>,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub pr_url: Option<String>,
}

/// Single agent status for swarm tracking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmAgentStatus {
    pub agent_id: String,
    pub name: Option<String>,
    pub status: AgentStatus,
    pub work_unit: String,
    pub pr_url: Option<String>,
    pub branch: Option<String>,
}

/// Swarm progress tracker - simplified.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwarmProgress {
    pub team_name: String,
    pub total: usize,
    pub running: usize,
    pub completed: usize,
    pub failed: usize,
    pub agents: Vec<SwarmAgentStatus>,
}

impl SwarmProgress {
    pub fn new(team_name: String) -> Self {
        Self {
            team_name,
            total: 0,
            running: 0,
            completed: 0,
            failed: 0,
            agents: Vec::new(),
        }
    }

    /// Format as JS-spec style status table.
    pub fn format_table(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!(
            "\n🐝 Swarm: {} | Running: {} | Done: {} | Failed: {}\n\n",
            self.team_name, self.running, self.completed, self.failed
        ));
        s.push_str("| # | Agent | Status | Work | PR |\n|---|-------|--------|------|----|\n");

        for (i, a) in self.agents.iter().enumerate() {
            let icon = match &a.status {
                AgentStatus::Running => "🔄",
                AgentStatus::Completed => "✅",
                AgentStatus::Failed(_) => "❌",
                AgentStatus::Cancelled => "⏹️",
            };
            let work = if a.work_unit.len() > 25 {
                format!("{}...", &a.work_unit[..25])
            } else {
                a.work_unit.clone()
            };
            let name = a.name.as_deref().unwrap_or("unknown");
            let pr = a.pr_url.as_deref().unwrap_or("--");
            s.push_str(&format!("| {} | {} | {} | {} | {} |\n", i + 1, name, icon, work, pr));
        }
        s
    }
}

/// Inter-agent message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentMessage {
    pub from: String,
    pub to: String,
    pub message: String,
    pub timestamp: DateTime<Utc>,
}

/// Sub-agent manager - simplified.
#[derive(Clone)]
pub struct SubagentManager {
    agents: Arc<RwLock<HashMap<String, AgentHandle>>>,
    teams: Arc<RwLock<HashMap<String, SwarmProgress>>>,
    messages: Arc<RwLock<HashMap<String, Vec<AgentMessage>>>>,
}

impl SubagentManager {
    pub fn new() -> Self {
        Self {
            agents: Arc::new(RwLock::new(HashMap::new())),
            teams: Arc::new(RwLock::new(HashMap::new())),
            messages: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Spawn a sub-agent.
    pub async fn spawn(&self, config: SubagentConfig) -> Result<AgentHandle> {
        let agent_id = config.agent_id.clone();
        info!("Spawning {:?} agent: {}", config.kind, agent_id);

        let worktree_path = if config.use_worktree {
            Some(setup_worktree(&config.cwd, &agent_id).await?)
        } else {
            None
        };

        let effective_cwd = worktree_path.as_ref().unwrap_or(&config.cwd).clone();
        let output = Arc::new(RwLock::new(String::new()));
        let started_at = Utc::now();

        let handle = AgentHandle {
            id: agent_id.clone(),
            kind: config.kind.clone(),
            cwd: effective_cwd.clone(),
            worktree_path: worktree_path.clone(),
            status: AgentStatus::Running,
            output: output.clone(),
            name: config.name.clone(),
            team_name: config.team_name.clone(),
            started_at,
            completed_at: None,
            pr_url: None,
        };

        self.agents.write().await.insert(agent_id.clone(), handle.clone());

        // Register in team progress.
        if let Some(ref team) = config.team_name {
            let mut teams = self.teams.write().await;
            let progress = teams.entry(team.clone()).or_insert_with(|| SwarmProgress::new(team.clone()));
            progress.total += 1;
            progress.running += 1;
            progress.agents.push(SwarmAgentStatus {
                agent_id: agent_id.clone(),
                name: config.name.clone(),
                status: AgentStatus::Running,
                work_unit: config.prompt.clone(),
                pr_url: None,
                branch: worktree_path.as_ref().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()),
            });
        }

        // Spawn background task.
        if config.run_in_background || config.kind == SubagentKind::Background {
            self.spawn_background_task(agent_id, worktree_path, config.team_name, output);
        }

        Ok(handle)
    }

    fn spawn_background_task(
        &self,
        agent_id: String,
        worktree: Option<PathBuf>,
        team_name: Option<String>,
        output: Arc<RwLock<String>>,
    ) {
        let agents = self.agents.clone();
        let teams = self.teams.clone();

        tokio::spawn(async move {
            // Simulate work.
            tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

            // Mark completed.
            if let Some(agent) = agents.write().await.get_mut(&agent_id) {
                agent.status = AgentStatus::Completed;
                agent.completed_at = Some(Utc::now());
            }

            // Update team progress.
            if let Some(ref team) = team_name {
                if let Some(progress) = teams.write().await.get_mut(team) {
                    progress.running = progress.running.saturating_sub(1);
                    progress.completed += 1;
                    if let Some(a) = progress.agents.iter_mut().find(|a| a.agent_id == agent_id) {
                        a.status = AgentStatus::Completed;
                    }
                }
            }

            // Cleanup worktree.
            if let Some(wt) = worktree {
                let _ = cleanup_worktree(&wt).await;
            }

            // Write output.
            let mut out = output.write().await;
            out.push_str("Agent completed\n");
        });
    }

    pub async fn get(&self, agent_id: &str) -> Option<AgentHandle> {
        self.agents.read().await.get(agent_id).cloned()
    }

    pub async fn send_message(&self, from: &str, to: &str, message: &str) -> Result<()> {
        let msg = AgentMessage {
            from: from.to_string(),
            to: to.to_string(),
            message: message.to_string(),
            timestamp: Utc::now(),
        };
        self.messages.write().await.entry(to.to_string()).or_default().push(msg);
        debug!("Message: {} -> {}", from, to);
        Ok(())
    }

    pub async fn read_messages(&self, recipient: &str, clear: bool) -> Vec<AgentMessage> {
        let mut queues = self.messages.write().await;
        let msgs = queues.get(recipient).cloned().unwrap_or_default();
        if clear {
            queues.remove(recipient);
        }
        msgs
    }

    pub async fn get_team_progress(&self, team_name: &str) -> Option<SwarmProgress> {
        self.teams.read().await.get(team_name).cloned()
    }

    pub async fn update_agent_pr(&self, agent_id: &str, pr_url: String) -> Result<()> {
        let mut agents = self.agents.write().await;
        let agent = agents.get_mut(agent_id).context("Agent not found")?;
        agent.pr_url = Some(pr_url.clone());

        if let Some(ref team) = agent.team_name {
            if let Some(progress) = self.teams.write().await.get_mut(team) {
                if let Some(a) = progress.agents.iter_mut().find(|a| a.agent_id == agent_id) {
                    a.pr_url = Some(pr_url);
                }
            }
        }
        Ok(())
    }

    pub async fn get_swarm_summary(&self, team_name: &str) -> Result<String> {
        let progress = self.get_team_progress(team_name).await.context("Team not found")?;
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

/// Create git worktree.
async fn setup_worktree(cwd: &Path, agent_id: &str) -> Result<PathBuf> {
    let base = cwd.join(".claude").join("worktrees");
    tokio::fs::create_dir_all(&base).await?;
    let wt_path = base.join(agent_id);

    let out = tokio::process::Command::new("git")
        .args(["worktree", "add", "--detach"])
        .arg(&wt_path)
        .current_dir(cwd)
        .output()
        .await
        .context("git worktree add")?;

    if !out.status.success() {
        anyhow::bail!("git worktree failed: {}", String::from_utf8_lossy(&out.stderr));
    }

    debug!("Worktree: {}", wt_path.display());
    Ok(wt_path)
}

/// Remove git worktree.
async fn cleanup_worktree(path: &Path) -> Result<()> {
    let out = tokio::process::Command::new("git")
        .args(["worktree", "remove", "--force"])
        .arg(path)
        .output()
        .await
        .context("git worktree remove")?;

    if !out.status.success() {
        warn!("Worktree cleanup failed: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_spawn_agent() {
        let mgr = SubagentManager::new();
        let config = SubagentConfig {
            kind: SubagentKind::Background,
            prompt: "test".to_string(),
            cwd: std::env::current_dir().unwrap(),
            use_worktree: false,
            agent_id: "test-1".to_string(),
            name: None,
            team_name: None,
            run_in_background: true,
        };

        let handle = mgr.spawn(config).await.unwrap();
        assert_eq!(handle.id, "test-1");
        assert_eq!(handle.status, AgentStatus::Running);
    }

    #[tokio::test]
    async fn test_message_passing() {
        let mgr = SubagentManager::new();
        mgr.send_message("agent-1", "agent-2", "hello").await.unwrap();

        let msgs = mgr.read_messages("agent-2", false).await;
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].message, "hello");
    }

    #[tokio::test]
    async fn test_swarm_progress() {
        let mgr = SubagentManager::new();
        let team = "test-team";

        for i in 0..3 {
            let config = SubagentConfig {
                kind: SubagentKind::Background,
                prompt: format!("task-{}", i),
                cwd: std::env::current_dir().unwrap(),
                use_worktree: false,
                agent_id: format!("agent-{}", i),
                name: Some(format!("worker-{}", i)),
                team_name: Some(team.to_string()),
                run_in_background: true,
            };
            mgr.spawn(config).await.unwrap();
        }

        tokio::time::sleep(tokio::time::Duration::from_millis(200)).await;

        let progress = mgr.get_team_progress(team).await.unwrap();
        assert_eq!(progress.total, 3);
        assert_eq!(progress.completed, 3);
    }

    #[test]
    fn test_format_table() {
        let mut progress = SwarmProgress::new("test".to_string());
        progress.agents.push(SwarmAgentStatus {
            agent_id: "a1".to_string(),
            name: Some("w1".to_string()),
            status: AgentStatus::Completed,
            work_unit: "task one".to_string(),
            pr_url: None,
            branch: None,
        });

        let table = progress.format_table();
        assert!(table.contains("🐝 Swarm"));
        assert!(table.contains("w1"));
        assert!(table.contains("✅"));
    }
}
