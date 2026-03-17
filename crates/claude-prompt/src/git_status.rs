//! Git status snapshot for system-reminder injection.

use std::path::Path;
use std::process::Command;

use tracing::{debug, warn};

/// Maximum character length for the git status snapshot.
const MAX_GIT_STATUS_CHARS: usize = 40_000;

/// Capture a git status snapshot for the given working directory.
///
/// Includes: current branch, main branch name, short status, and last 5 commits.
/// Returns `None` if the directory is not a git repository.
pub fn capture_git_status(cwd: &Path) -> Option<String> {
    // Check if this is a git repo
    if !is_git_repo(cwd) {
        debug!("Not a git repository: {}", cwd.display());
        return None;
    }

    let mut parts = Vec::new();

    // Current branch
    if let Some(branch) = git_current_branch(cwd) {
        parts.push(format!("On branch: {}", branch));
    }

    // Main branch detection
    if let Some(main_branch) = git_main_branch(cwd) {
        parts.push(format!("Main branch: {}", main_branch));
    }

    // Short status
    if let Some(status) = git_status_short(cwd) {
        if !status.is_empty() {
            parts.push(format!("Status:\n{}", status));
        } else {
            parts.push("Status: clean".to_string());
        }
    }

    // Last 5 commits
    if let Some(log) = git_recent_commits(cwd, 5) {
        if !log.is_empty() {
            parts.push(format!("Recent commits:\n{}", log));
        }
    }

    if parts.is_empty() {
        return None;
    }

    let mut result = parts.join("\n\n");

    // Truncate if too long
    if result.len() > MAX_GIT_STATUS_CHARS {
        result.truncate(MAX_GIT_STATUS_CHARS);
        result.push_str("\n... (truncated)");
    }

    Some(result)
}

/// Check if the directory is inside a git repository.
fn is_git_repo(cwd: &Path) -> bool {
    Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(cwd)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Get the current branch name.
fn git_current_branch(cwd: &Path) -> Option<String> {
    run_git(cwd, &["rev-parse", "--abbrev-ref", "HEAD"])
}

/// Detect the main/default branch name.
///
/// Checks for common names: main, master, develop, trunk.
fn git_main_branch(cwd: &Path) -> Option<String> {
    // Try to determine from remote HEAD
    if let Some(remote_head) = run_git(cwd, &["symbolic-ref", "refs/remotes/origin/HEAD"]) {
        if let Some(branch) = remote_head.strip_prefix("refs/remotes/origin/") {
            return Some(branch.to_string());
        }
    }

    // Fall back to checking common branch names
    let candidates = ["main", "master", "develop", "trunk"];
    for candidate in &candidates {
        let result = Command::new("git")
            .args(["show-ref", "--verify", "--quiet", &format!("refs/heads/{}", candidate)])
            .current_dir(cwd)
            .output();

        if result.map(|o| o.status.success()).unwrap_or(false) {
            return Some(candidate.to_string());
        }
    }

    None
}

/// Get the short status output.
fn git_status_short(cwd: &Path) -> Option<String> {
    run_git(cwd, &["status", "--short"])
}

/// Get the last N commits in oneline format.
fn git_recent_commits(cwd: &Path, count: usize) -> Option<String> {
    run_git(
        cwd,
        &[
            "log",
            "--oneline",
            &format!("-{}", count),
            "--no-decorate",
        ],
    )
}

/// Run a git command and return stdout as a trimmed string.
fn run_git(cwd: &Path, args: &[&str]) -> Option<String> {
    match Command::new("git").args(args).current_dir(cwd).output() {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if stdout.is_empty() {
                None
            } else {
                Some(stdout)
            }
        }
        Ok(_) => None,
        Err(e) => {
            warn!("Git command failed: {}", e);
            None
        }
    }
}
