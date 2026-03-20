//! Batch skill - runs tasks in parallel using git worktrees and sub-agent swarm.
//!
//! Implements the JS spec batch orchestration:
//! 1. Phase 1: Research and plan with numbered work units
//! 2. Phase 2: Spawn one background agent per work unit with worktree isolation
//! 3. Phase 3: Track progress via status table, parse PR URLs from results

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::types::{Skill, SkillSource, SkillType};

/// Returns the built-in batch skill with executable workflow.
pub fn batch_skill() -> Skill {
    Skill {
        name: "batch".to_string(),
        description: "Run tasks in parallel using git worktrees and sub-agent swarm".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
            "Edit".to_string(),
            "Write".to_string(),
            "Agent".to_string(),
            "SendMessage".to_string(),
            "ReadMessages".to_string(),
        ],
        argument_hint: Some("<task_description>".to_string()),
        when_to_use: Some(
            "When the user wants to perform multiple independent tasks in parallel".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Local,
        is_enabled: true,
        paths: vec![],
        prompt: BATCH_PROMPT.to_string(),
        source_dir: None,
    }
}

const BATCH_PROMPT: &str = r#"# Batch Processing Skill - Parallel Agent Swarm

Run a prompt across multiple files or targets in parallel, using git worktrees for isolation and sub-agents for execution.

## Argument Format
`<prompt> <file_glob_or_list>`

Examples:
- `/batch "add docstrings" src/**/*.rs`
- `/batch "convert to TypeScript" src/utils/*.js src/helpers/*.js`
- `/batch "fix lint errors" $(git diff --name-only)`

## Process (JS Spec 3-Phase Pattern)

### Phase 1: Research and Plan
1. Enter plan mode via `EnterPlanMode` tool
2. Launch Explore agents to research scope
3. Decompose into 5-30 independent work units
4. Determine e2e test recipe
5. Write plan file
6. Call `ExitPlanMode` for approval

### Phase 2: Spawn Workers
After plan approval, spawn one background agent per work unit:

All agents MUST use:
- `isolation: "worktree"` - git worktree isolation
- `run_in_background: true` - async execution
- `team_name: "<unique_team_name>"` - swarm coordination

Launch all in a single message block for maximum parallelism.

Each worker prompt must be fully self-contained:
- Goal
- File list
- Conventions
- E2E test recipe

### Phase 3: Track Progress
Render a status table:

```
| # | Unit         | Status  | PR  |
|---|-------------|---------|-----|
| 1 | auth-module | running | --  |
| 2 | api-layer   | done    | url |
| 3 | ui-forms    | failed  | --  |
```

Update as completion notifications arrive. Final summary: "22/24 units landed as PRs".

## Arguments
$ARGUMENTS
"#;

/// Result of a batch operation.
#[derive(Debug, Clone)]
pub struct BatchResult {
    /// Team/swarm name.
    pub team_name: String,
    /// Total number of targets.
    pub total_targets: usize,
    /// Number of successful operations.
    pub successful: usize,
    /// Number of failed operations.
    pub failed: usize,
    /// Number of skipped operations.
    pub skipped: usize,
    /// Details for each target.
    pub details: Vec<BatchTargetResult>,
}

/// Result for a single target in the batch.
#[derive(Debug, Clone)]
pub struct BatchTargetResult {
    /// The target file/path.
    pub target: String,
    /// Agent ID that processed this target.
    pub agent_id: String,
    /// Whether the operation succeeded.
    pub success: bool,
    /// Output or error message.
    pub message: String,
    /// The worktree branch name.
    pub branch: Option<String>,
    /// PR URL if created.
    pub pr_url: Option<String>,
}

/// Parse batch arguments into prompt and targets.
pub fn parse_batch_args(args: &str) -> Result<(String, Vec<String>)> {
    let args = args.trim();

    if args.is_empty() {
        anyhow::bail!("No arguments provided. Usage: /batch \"<prompt>\" <targets>");
    }

    // Check if first part is quoted (the prompt)
    let (prompt, targets_str) = if args.starts_with('"') {
        // Find closing quote
        if let Some(end_quote) = args[1..].find('"') {
            let prompt = args[1..end_quote + 1].to_string();
            let rest = args[end_quote + 2..].trim();
            (prompt, rest)
        } else {
            anyhow::bail!("Unclosed quote in prompt");
        }
    } else if args.starts_with('\'') {
        // Single quoted
        if let Some(end_quote) = args[1..].find('\'') {
            let prompt = args[1..end_quote + 1].to_string();
            let rest = args[end_quote + 2..].trim();
            (prompt, rest)
        } else {
            anyhow::bail!("Unclosed quote in prompt");
        }
    } else {
        // No quotes - split on first space
        if let Some(space_pos) = args.find(' ') {
            let prompt = args[..space_pos].to_string();
            let rest = args[space_pos + 1..].trim();
            (prompt, rest)
        } else {
            anyhow::bail!("Missing targets. Usage: /batch \"<prompt>\" <targets>");
        }
    };

    // Check if targets_str is empty (no targets provided)
    if targets_str.is_empty() {
        anyhow::bail!("No targets provided. Usage: /batch \"<prompt>\" <targets>");
    }

    // Parse targets (space-separated or glob patterns)
    let targets = if targets_str.is_empty() {
        vec![]
    } else {
        expand_targets(targets_str)?
    };

    Ok((prompt, targets))
}

/// Expand glob patterns into file list.
fn expand_targets(pattern: &str) -> Result<Vec<String>> {
    let mut targets = Vec::new();

    // Check for shell expansion like $(git diff --name-only)
    if pattern.starts_with("$(") && pattern.ends_with(')') {
        let cmd = &pattern[2..pattern.len() - 1];
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .output()?;

        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines() {
                if !line.trim().is_empty() {
                    targets.push(line.trim().to_string());
                }
            }
        }
    } else {
        // Space-separated list or single pattern
        for part in pattern.split_whitespace() {
            if part.contains('*') || part.contains('?') {
                // It's a glob pattern - expand it
                let expanded = expand_glob(part)?;
                targets.extend(expanded);
            } else {
                targets.push(part.to_string());
            }
        }
    }

    Ok(targets)
}

/// Expand a glob pattern into matching files.
fn expand_glob(pattern: &str) -> Result<Vec<String>> {
    let mut files = Vec::new();

    for entry in glob::glob(pattern)? {
        match entry {
            Ok(path) => {
                if path.is_file() {
                    if let Some(path_str) = path.to_str() {
                        files.push(path_str.to_string());
                    }
                }
            }
            Err(e) => {
                tracing::warn!("Glob error for {}: {}", pattern, e);
            }
        }
    }

    if files.is_empty() {
        tracing::warn!("Glob pattern {} matched no files", pattern);
    }

    Ok(files)
}

/// Execute the batch skill workflow using sub-agent swarm.
///
/// This is the main entry point for batch execution. It:
/// 1. Parses arguments and validates targets
/// 2. Creates a team name for swarm coordination
/// 3. Spawns one background agent per target with worktree isolation
/// 4. Returns immediately (agents run in background)
pub async fn execute_batch_swarm(
    cwd: &Path,
    args: &str,
    subagent_manager: Arc<claude_agent::SubagentManager>,
) -> Result<BatchResult> {
    let (prompt, targets) = parse_batch_args(args)?;

    if targets.is_empty() {
        anyhow::bail!("No targets found. Check your file paths or glob patterns.");
    }

    tracing::info!(
        "Starting batch swarm: {} targets with prompt: {}",
        targets.len(),
        prompt
    );

    // Validate targets exist
    let mut valid_targets = Vec::new();
    let mut skipped = 0;

    for target in &targets {
        let path = cwd.join(target);
        if path.exists() {
            valid_targets.push(target.clone());
        } else {
            tracing::warn!("Target not found: {}", target);
            skipped += 1;
        }
    }

    if valid_targets.is_empty() {
        anyhow::bail!("No valid targets found. All specified paths do not exist.");
    }

    // Create unique team name for this batch operation
    let team_name = format!("batch-{}", uuid::Uuid::new_v4());

    // Spawn agents in parallel for each target
    let mut spawned_agents = Vec::new();

    for (i, target) in valid_targets.iter().enumerate() {
        let agent_id = format!("{}-agent-{}", team_name, i);
        let _branch_name = format!("{}-{}", team_name, i);

        // Create self-contained worker prompt
        let worker_prompt = create_worker_prompt(&prompt, target, cwd)?;

        // Spawn background agent with worktree isolation
        let config = claude_agent::SubagentConfig {
            kind: claude_agent::SubagentKind::Teammate,
            prompt: worker_prompt,
            cwd: cwd.to_path_buf(),
            model: None,
            use_worktree: true,
            max_turns: 0,
            agent_id: agent_id.clone(),
            name: Some(format!("worker-{}", i)),
            team_name: Some(team_name.clone()),
            mode: None,
            run_in_background: true,
        };

        match subagent_manager.spawn(config).await {
            Ok(handle) => {
                spawned_agents.push((target.clone(), handle));
            }
            Err(e) => {
                tracing::error!("Failed to spawn agent for {}: {}", target, e);
            }
        }
    }

    tracing::info!("Spawned {} batch agents in team '{}'", spawned_agents.len(), team_name);

    // Build initial result (agents are running in background)
    let details = spawned_agents
        .iter()
        .map(|(target, handle)| BatchTargetResult {
            target: target.clone(),
            agent_id: handle.id.clone(),
            success: false, // Will be updated when agents complete
            message: format!("Agent {} started", handle.id),
            branch: handle.worktree_path.as_ref().map(|p| p.file_name().unwrap().to_string_lossy().to_string()),
            pr_url: None,
        })
        .collect();

    Ok(BatchResult {
        team_name,
        total_targets: targets.len(),
        successful: 0,
        failed: 0,
        skipped,
        details,
    })
}

/// Execute the batch skill (legacy sync version for backward compatibility).
/// This is a stub that will be replaced with execute_batch_swarm when SubagentManager is available.
pub fn execute_batch(cwd: &Path, args: &str) -> Result<BatchResult> {
    let (prompt, targets) = parse_batch_args(args)?;

    if targets.is_empty() {
        anyhow::bail!("No targets found. Check your file paths or glob patterns.");
    }

    tracing::info!("Starting batch (legacy mode): {} targets", targets.len());

    // Validate targets exist
    let mut valid_targets = Vec::new();
    let mut skipped = 0;

    for target in &targets {
        let path = cwd.join(target);
        if path.exists() {
            valid_targets.push(target.clone());
        } else {
            tracing::warn!("Target not found: {}", target);
            skipped += 1;
        }
    }

    if valid_targets.is_empty() {
        anyhow::bail!("No valid targets found. All specified paths do not exist.");
    }

    // In legacy mode, we just return info about what would be done
    // The full swarm execution requires SubagentManager
    let details = valid_targets
        .iter()
        .map(|target| BatchTargetResult {
            target: target.clone(),
            agent_id: String::new(),
            success: false,
            message: "Legacy mode: requires SubagentManager for full execution".to_string(),
            branch: None,
            pr_url: None,
        })
        .collect();

    Ok(BatchResult {
        team_name: "legacy-batch".to_string(),
        total_targets: targets.len(),
        successful: 0,
        failed: 0,
        skipped,
        details,
    })
}

/// Create a self-contained worker prompt for a batch agent.
fn create_worker_prompt(prompt: &str, target: &str, cwd: &Path) -> Result<String> {
    Ok(format!(
        r#"# Batch Worker Task

## Goal
{}

## Target File
{}

## Working Directory
{}

## Instructions
1. Read the target file
2. Apply the transformation described in the goal
3. Write the changes back
4. Create a git commit with a descriptive message
5. Create a pull request (if possible) or note the branch name

## Conventions
- Keep changes minimal and focused
- Follow existing code style
- Add tests if applicable
- Update documentation if needed

## Output
Report your results including:
- What changes were made
- The branch name
- PR URL (if created)
"#,
        prompt, target, cwd.display()
    ))
}

/// Get swarm progress for a batch operation.
pub async fn get_batch_progress(
    subagent_manager: &claude_agent::SubagentManager,
    team_name: &str,
) -> Option<String> {
    subagent_manager.get_swarm_summary(team_name).await.ok()
}

/// Format batch results as a summary table.
pub fn format_batch_results(result: &BatchResult) -> String {
    let mut output = String::new();

    output.push_str(&format!(
        "\n📊 Batch Operation Summary\n"
    ));
    output.push_str(&format!(
        "Team: {} | Total: {} | Success: {} | Failed: {} | Skipped: {}\n\n",
        result.team_name, result.total_targets, result.successful, result.failed, result.skipped
    ));

    output.push_str("| File | Agent | Status | Branch | PR |\n");
    output.push_str("|------|-------|--------|--------|----|\n");

    for detail in &result.details {
        let status = if detail.success { "✅" } else { "⏳" };
        let branch_display = detail.branch.as_deref().unwrap_or("--");
        let pr_display = detail.pr_url.as_deref().unwrap_or("--");
        output.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            detail.target, detail.agent_id, status, branch_display, pr_display
        ));
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_batch_args_quoted() {
        let (prompt, targets) = parse_batch_args("\"add docs\" file1.rs file2.rs").unwrap();
        assert_eq!(prompt, "add docs");
        assert_eq!(targets, vec!["file1.rs", "file2.rs"]);
    }

    #[test]
    fn test_parse_batch_args_single_quoted() {
        let (prompt, targets) = parse_batch_args("'fix lint' src/main.rs").unwrap();
        assert_eq!(prompt, "fix lint");
        assert_eq!(targets, vec!["src/main.rs"]);
    }

    #[test]
    fn test_parse_batch_args_no_quotes() {
        let (prompt, targets) = parse_batch_args("fix src/test.rs").unwrap();
        assert_eq!(prompt, "fix");
        assert_eq!(targets, vec!["src/test.rs"]);
    }

    #[test]
    fn test_parse_batch_args_empty() {
        assert!(parse_batch_args("").is_err());
        assert!(parse_batch_args("   ").is_err());
    }

    #[test]
    fn test_parse_batch_args_missing_targets() {
        assert!(parse_batch_args("\"prompt\"").is_err());
    }
}
