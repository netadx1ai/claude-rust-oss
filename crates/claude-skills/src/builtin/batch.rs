//! Batch skill - runs tasks in parallel using git worktrees.

use anyhow::{Context, Result};
use git2::Repository;
use std::path::{Path, PathBuf};
use std::thread;

use crate::types::{Skill, SkillSource, SkillType};

/// Returns the built-in batch skill with executable workflow.
pub fn batch_skill() -> Skill {
    Skill {
        name: "batch".to_string(),
        description: "Run tasks in parallel using git worktrees".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
            "Edit".to_string(),
            "Write".to_string(),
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

const BATCH_PROMPT: &str = r#"# Batch Processing Skill

Run a prompt across multiple files or targets in parallel, using git worktrees for isolation.

## Argument Format
`<prompt> <file_glob_or_list>`

Examples:
- `/batch "add docstrings" src/**/*.rs`
- `/batch "convert to TypeScript" src/utils/*.js src/helpers/*.js`
- `/batch "fix lint errors" $(git diff --name-only)`

## Process

1. **Parse targets**: Expand globs and collect the list of files/targets.
2. **Validate**: Ensure all targets exist. Report missing files and skip them.
3. **Plan sub-tasks**: Create one sub-task per file.
4. **Execute in parallel**: Use git worktrees for isolation.
5. **Collect results**: Aggregate success/failure for each sub-task.
6. **Report**: Summary table with status for each file.

## Arguments
$ARGUMENTS
"#;

/// Result of a batch operation.
#[derive(Debug, Clone)]
pub struct BatchResult {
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
    /// Whether the operation succeeded.
    pub success: bool,
    /// Output or error message.
    pub message: String,
    /// The worktree branch name (if applicable).
    pub branch: Option<String>,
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

/// Execute the batch skill workflow.
pub fn execute_batch(
    cwd: &Path,
    args: &str,
) -> Result<BatchResult> {
    let (prompt, targets) = parse_batch_args(args)?;
    
    if targets.is_empty() {
        anyhow::bail!("No targets found. Check your file paths or glob patterns.");
    }
    
    tracing::info!("Starting batch operation: {} targets with prompt: {}", targets.len(), prompt);
    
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
    
    // Open repository for worktree operations
    let repo = Repository::discover(cwd)
        .with_context(|| "Not a git repository. Batch requires git worktrees.")?;
    
    // Execute in parallel using worktrees
    let mut handles = Vec::new();
    let base_branch = get_current_branch(&repo)?;
    
    for (i, target) in valid_targets.iter().enumerate() {
        let repo_path = cwd.to_path_buf();
        let target_clone = target.clone();
        let prompt_clone = prompt.clone();
        let base_branch_clone = base_branch.clone();
        
        let handle = thread::spawn(move || {
            execute_batch_target(
                &repo_path,
                &target_clone,
                &prompt_clone,
                &base_branch_clone,
                i,
            )
        });
        
        handles.push((target.clone(), handle));
    }
    
    // Collect results
    let mut details = Vec::new();
    let mut successful = 0;
    let mut failed = 0;
    
    for (target, handle) in handles {
        match handle.join() {
            Ok(result) => {
                match result {
                    Ok(target_result) => {
                        if target_result.success {
                            successful += 1;
                        } else {
                            failed += 1;
                        }
                        details.push(target_result);
                    }
                    Err(e) => {
                        failed += 1;
                        details.push(BatchTargetResult {
                            target,
                            success: false,
                            message: e.to_string(),
                            branch: None,
                        });
                    }
                }
            }
            Err(_) => {
                failed += 1;
                details.push(BatchTargetResult {
                    target,
                    success: false,
                    message: "Thread panicked".to_string(),
                    branch: None,
                });
            }
        }
    }
    
    Ok(BatchResult {
        total_targets: targets.len(),
        successful,
        failed,
        skipped,
        details,
    })
}

/// Execute a single batch target in a worktree.
fn execute_batch_target(
    repo_path: &Path,
    target: &str,
    prompt: &str,
    base_branch: &str,
    index: usize,
) -> Result<BatchTargetResult> {
    let worktree_name = format!("batch-{}-{}", base_branch.replace('/', "-"), index);
    
    // Open repository
    let repo = Repository::discover(repo_path)?;
    
    // Create worktree
    let worktree_path = repo_path.parent()
        .context("No parent directory")?
        .join(&worktree_name);
    
    // Clean up if exists
    if worktree_path.exists() {
        std::fs::remove_dir_all(&worktree_path)?;
    }
    
    // Add worktree
    let _worktree = repo.worktree(&worktree_name, &worktree_path, None)?;
    
    // Execute the task in the worktree
    let result = execute_task_in_worktree(&worktree_path, target, prompt);
    
    // Clean up worktree
    let _ = std::fs::remove_dir_all(&worktree_path);
    
    match result {
        Ok(message) => Ok(BatchTargetResult {
            target: target.to_string(),
            success: true,
            message,
            branch: Some(worktree_name),
        }),
        Err(e) => Ok(BatchTargetResult {
            target: target.to_string(),
            success: false,
            message: e.to_string(),
            branch: Some(worktree_name),
        }),
    }
}

/// Execute the actual task in a worktree.
fn execute_task_in_worktree(
    worktree_path: &Path,
    target: &str,
    prompt: &str,
) -> Result<String> {
    // For now, just simulate the task
    // In a full implementation, this would:
    // 1. Read the target file
    // 2. Apply the prompt transformation
    // 3. Write back the changes
    // 4. Commit the changes
    
    let target_path = worktree_path.join(target);
    
    if !target_path.exists() {
        anyhow::bail!("Target file not found in worktree: {}", target);
    }
    
    // Read the file
    let content = std::fs::read_to_string(&target_path)?;
    
    // Simulate processing (in real impl, this would use AI)
    let new_content = process_with_prompt(&content, prompt)?;
    
    // Write back
    std::fs::write(&target_path, new_content)?;
    
    Ok(format!("Processed {} with prompt: {}", target, prompt))
}

/// Process content with a prompt (stub for AI processing).
fn process_with_prompt(content: &str, prompt: &str) -> Result<String> {
    // In a full implementation, this would call the AI model
    // For now, just return the content with a comment
    Ok(format!(
        "// Processed with: {}\n{}",
        prompt,
        content
    ))
}

/// Get the current branch name.
fn get_current_branch(repo: &Repository) -> Result<String> {
    let head = repo.head()?;
    let shorthand = head.shorthand()
        .context("No current branch")?;
    Ok(shorthand.to_string())
}

/// Format batch results as a summary table.
pub fn format_batch_results(result: &BatchResult) -> String {
    let mut output = String::new();
    
    output.push_str(&format!(
        "\n📊 Batch Operation Summary\n"
    ));
    output.push_str(&format!(
        "Total: {} | Success: {} | Failed: {} | Skipped: {}\n\n",
        result.total_targets,
        result.successful,
        result.failed,
        result.skipped
    ));
    
    output.push_str("| File | Status | Details |\n");
    output.push_str("|------|--------|--------|\n");
    
    for detail in &result.details {
        let status = if detail.success { "✅" } else { "❌" };
        let msg = if detail.message.len() > 50 {
            format!("{}...", &detail.message[..50])
        } else {
            detail.message.clone()
        };
        output.push_str(&format!(
            "| {} | {} | {} |\n",
            detail.target, status, msg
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

    #[test]
    fn test_format_batch_results() {
        let result = BatchResult {
            total_targets: 3,
            successful: 2,
            failed: 1,
            skipped: 0,
            details: vec![
                BatchTargetResult {
                    target: "file1.rs".to_string(),
                    success: true,
                    message: "Processed successfully".to_string(),
                    branch: Some("batch-main-0".to_string()),
                },
                BatchTargetResult {
                    target: "file2.rs".to_string(),
                    success: false,
                    message: "Error: file not found".to_string(),
                    branch: Some("batch-main-1".to_string()),
                },
            ],
        };
        
        let output = format_batch_results(&result);
        assert!(output.contains("Batch Operation Summary"));
        assert!(output.contains("file1.rs"));
        assert!(output.contains("file2.rs"));
        assert!(output.contains("✅"));
        assert!(output.contains("❌"));
    }
}
