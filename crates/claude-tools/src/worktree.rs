//! Worktree tools — EnterWorktree, ExitWorktree.
//!
//! Features:
//! - git worktree add/remove
//! - Branch management
//! - Cleanup on exit

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::path::PathBuf;

// ---------------------------------------------------------------------------
// EnterWorktreeTool
// ---------------------------------------------------------------------------

pub struct EnterWorktreeTool;

#[async_trait]
impl Tool for EnterWorktreeTool {
    fn name(&self) -> &str {
        "EnterWorktree"
    }

    fn description(&self) -> &str {
        "Create and enter a git worktree for isolated work"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Create a git worktree and switch the working directory to it.\n\
         Useful for isolating changes on a separate branch without affecting \
         the main working directory."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["branch"],
            "properties": {
                "branch": {
                    "type": "string",
                    "description": "Branch name for the worktree"
                },
                "path": {
                    "type": "string",
                    "description": "Path for the worktree (default: auto-generated)"
                },
                "base_branch": {
                    "type": "string",
                    "description": "Branch to base the new worktree on (default: HEAD)"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let branch = input
            .get("branch")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if branch.is_empty() {
            bail!("branch name is required");
        }
        if branch.len() > 64 {
            bail!("branch name too long (max 64 chars): {branch}");
        }
        if !branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' || c == '/')
        {
            bail!("invalid branch name (letters, digits, dots, underscores, dashes, slashes only): {branch}");
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let branch = input["branch"].as_str().unwrap_or("").to_string();
        let base_branch = input
            .get("base_branch")
            .and_then(|v| v.as_str())
            .unwrap_or("HEAD")
            .to_string();

        // Generate worktree path.
        let worktree_path = input
            .get("path")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let parent = ctx.cwd.parent().unwrap_or(&ctx.cwd);
                parent.join(format!(".worktrees/{branch}"))
            });

        // Check if we're in a git repo.
        let git_check = tokio::process::Command::new("git")
            .args(["rev-parse", "--git-dir"])
            .current_dir(&ctx.cwd)
            .output()
            .await?;

        if !git_check.status.success() {
            return Ok(ToolResult::Error(
                "Not in a git repository. Cannot create worktree.".to_string(),
            ));
        }

        // Create the worktree.
        let output = tokio::process::Command::new("git")
            .args([
                "worktree",
                "add",
                "-b",
                &branch,
                &worktree_path.display().to_string(),
                &base_branch,
            ])
            .current_dir(&ctx.cwd)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .output()
            .await?;

        if !output.status.success() {
            // Try without -b if branch already exists.
            let output2 = tokio::process::Command::new("git")
                .args([
                    "worktree",
                    "add",
                    &worktree_path.display().to_string(),
                    &branch,
                ])
                .current_dir(&ctx.cwd)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .output()
                .await?;

            if !output2.status.success() {
                let stderr = String::from_utf8_lossy(&output2.stderr);
                return Ok(ToolResult::Error(format!(
                    "Failed to create worktree: {stderr}"
                )));
            }
        }

        // Switch cwd to worktree.
        ctx.cwd = worktree_path.clone();

        Ok(ToolResult::Text(format!(
            "Entered worktree at {} on branch {branch}",
            worktree_path.display()
        )))
    }

}

// ---------------------------------------------------------------------------
// ExitWorktreeTool
// ---------------------------------------------------------------------------

pub struct ExitWorktreeTool;

#[async_trait]
impl Tool for ExitWorktreeTool {
    fn name(&self) -> &str {
        "ExitWorktree"
    }

    fn description(&self) -> &str {
        "Exit a git worktree and return to the main directory"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Exit the current git worktree and return to the original working directory.\n\
         Optionally removes the worktree."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "remove": {
                    "type": "boolean",
                    "description": "Remove the worktree after exiting (default: false)"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(
        &self,
        _input: &serde_json::Value,
        _ctx: &ToolContext,
    ) -> Result<()> {
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let remove = input
            .get("remove")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let current_worktree = ctx.cwd.clone();

        // Find the main git dir.
        let output = tokio::process::Command::new("git")
            .args(["worktree", "list", "--porcelain"])
            .current_dir(&ctx.cwd)
            .stdout(std::process::Stdio::piped())
            .output()
            .await?;

        let stdout = String::from_utf8_lossy(&output.stdout);

        // Parse the first worktree (main one) from the list.
        let main_worktree = stdout
            .lines()
            .find(|l| l.starts_with("worktree "))
            .and_then(|l| l.strip_prefix("worktree "))
            .map(|s| PathBuf::from(s.trim()));

        if let Some(main_path) = main_worktree {
            ctx.cwd = main_path.clone();

            if remove {
                let _ = tokio::process::Command::new("git")
                    .args([
                        "worktree",
                        "remove",
                        "--force",
                        &current_worktree.display().to_string(),
                    ])
                    .current_dir(&main_path)
                    .output()
                    .await;

                Ok(ToolResult::Text(format!(
                    "Exited and removed worktree at {}. Now in {}",
                    current_worktree.display(),
                    main_path.display()
                )))
            } else {
                Ok(ToolResult::Text(format!(
                    "Exited worktree. Now in {}",
                    main_path.display()
                )))
            }
        } else {
            Ok(ToolResult::Error(
                "Could not determine main worktree path".to_string(),
            ))
        }
    }

}
