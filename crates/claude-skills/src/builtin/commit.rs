//! Git commit skill - creates commits with AI-generated messages.

use anyhow::{Context, Result};
use git2::{Repository, StatusOptions};
use std::fmt::Write;
use std::path::Path;

use crate::types::{Skill, SkillSource, SkillType};

/// Returns the built-in git commit skill with executable workflow.
pub fn commit_skill() -> Skill {
    Skill {
        name: "commit".to_string(),
        description: "Create a git commit with a well-crafted message".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
        ],
        argument_hint: Some("-m 'optional message'".to_string()),
        when_to_use: Some(
            "When the user asks to commit changes, create a PR, or save their work".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Local, // Changed from Prompt to Local for direct execution
        is_enabled: true,
        paths: vec![],
        prompt: COMMIT_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const COMMIT_PROMPT: &str = r#"# Git Commit

## Git Safety Protocol
- NEVER update the git config
- NEVER run destructive git commands (push --force, reset --hard, checkout .) unless explicitly requested
- NEVER skip hooks (--no-verify, --no-gpg-sign) unless explicitly requested
- NEVER force push to main/master — warn the user if they request it
- CRITICAL: Always create NEW commits rather than amending unless explicitly requested
- When a pre-commit hook fails, the commit did NOT happen — fix the issue and create a NEW commit (never --amend)
- Don't commit files with secrets (.env, credentials.json, etc.) — warn the user
- Never use git commands with -i flag (git rebase -i, git add -i)

## Steps

1. Run these commands in parallel to understand the current state:
   - `git status` — see all untracked/modified files
   - `git diff HEAD` — see staged and unstaged changes
   - `git log --oneline -10` — see recent commit message style

2. Analyze all changes and draft a commit message:
   - Follow the repository's existing commit message style
   - Draft a concise (1-2 sentences) message focusing on "why" not "what"
   - Don't commit files that likely contain secrets

3. Stage relevant files by name (prefer specific files over `git add -A`):
   ```
   git add <file1> <file2> ...
   ```

4. Create the commit using HEREDOC syntax:
   ```
   git commit -m "$(cat <<'EOF'
   Commit message here.

   Co-Authored-By: Claude Opus 4.6 (1M context) <noreply@anthropic.com>
   EOF
   )"
   ```

5. Run `git status` after the commit to verify success.

## Arguments
$ARGUMENTS
"#;

/// Execute the commit skill workflow.
///
/// This performs:
/// 1. Git status check
/// 2. Diff analysis for commit message generation
/// 3. Commit creation
///
/// Returns the commit hash on success.
pub fn execute_commit(cwd: &Path, message: Option<&str>) -> Result<CommitResult> {
    // Open the repository
    let repo = Repository::discover(cwd)
        .with_context(|| format!("Not a git repository: {}", cwd.display()))?;

    // Check repository state
    let repo_state = check_repo_state(&repo)?;
    
    if repo_state.has_conflicts {
        anyhow::bail!("Repository has merge conflicts. Please resolve them first.");
    }

    // Get staged files
    let mut staged_files = get_staged_files(&repo)?;

    if staged_files.is_empty() {
        // No staged files - stage all changes
        stage_all_changes(&repo)?;
        // Re-get staged files after staging
        staged_files = get_staged_files(&repo)?;
    }

    // Get the diff for commit message generation
    let diff = generate_diff(&repo)?;

    // Generate or use provided commit message
    let commit_message = if let Some(msg) = message {
        msg.to_string()
    } else {
        generate_commit_message(&diff)?
    };

    // Create the commit
    let commit_hash = create_commit(&repo, &commit_message)?;

    Ok(CommitResult {
        commit_hash,
        message: commit_message,
        files_changed: staged_files.len(),
    })
}

/// Result of a commit operation.
#[derive(Debug, Clone)]
pub struct CommitResult {
    /// The commit hash (short form).
    pub commit_hash: String,
    /// The commit message used.
    pub message: String,
    /// Number of files changed.
    pub files_changed: usize,
}

/// Repository state information.
#[allow(dead_code)]
struct RepoState {
    has_conflicts: bool,
    current_branch: Option<String>,
    commits_ahead: usize,
    commits_behind: usize,
}

/// Check the repository state for any issues.
fn check_repo_state(repo: &Repository) -> Result<RepoState> {
    let mut has_conflicts = false;
    
    // Check for merge conflicts
    if repo.state() == git2::RepositoryState::Merge {
        has_conflicts = true;
    }

    // Get current branch
    let head = repo.head();
    let current_branch = match head {
        Ok(h) => {
            if let Some(name) = h.shorthand() {
                Some(name.to_string())
            } else {
                None
            }
        }
        Err(_) => None,
    };

    // Get ahead/behind count
    let (commits_ahead, commits_behind) = get_ahead_behind(repo)?;

    Ok(RepoState {
        has_conflicts,
        current_branch,
        commits_ahead,
        commits_behind,
    })
}

/// Get the number of commits ahead and behind the upstream branch.
fn get_ahead_behind(repo: &Repository) -> Result<(usize, usize)> {
    let head = match repo.head() {
        Ok(h) => h,
        Err(_) => return Ok((0, 0)),
    };

    let branch = match head.shorthand() {
        Some(name) => name.to_string(),
        None => return Ok((0, 0)),
    };

    // Try to get upstream
    let Ok(upstream_name) = repo.find_branch(&branch, git2::BranchType::Local)?.upstream() else {
        return Ok((0, 0));
    };

    let local_oid = head.target().context("No HEAD target")?;
    let upstream_oid = upstream_name.get().target().context("No upstream target")?;

    let (ahead, behind) = repo.graph_ahead_behind(local_oid, upstream_oid)?;

    Ok((ahead, behind))
}

/// Get list of staged files.
fn get_staged_files(repo: &Repository) -> Result<Vec<String>> {
    let mut opts = StatusOptions::new();
    opts.include_untracked(true);
    
    let statuses = repo.statuses(Some(&mut opts))?;
    let mut files = Vec::new();

    for entry in statuses.iter() {
        if entry.status().is_index_new() || entry.status().is_index_modified() {
            if let Some(path) = entry.path() {
                files.push(path.to_string());
            }
        }
    }

    Ok(files)
}

/// Stage all modified and new files (excluding likely secrets).
fn stage_all_changes(repo: &Repository) -> Result<()> {
    let mut opts = StatusOptions::new();
    opts.include_untracked(true);
    
    let statuses = repo.statuses(Some(&mut opts))?;
    
    for entry in statuses.iter() {
        if let Some(path) = entry.path() {
            // Skip likely secret files
            if is_likely_secret_file(path) {
                tracing::warn!("Skipping likely secret file: {}", path);
                continue;
            }

            // Stage the file
            let mut index = repo.index()?;
            index.add_path(path.as_ref())?;
            index.write()?;
        }
    }

    Ok(())
}

/// Check if a file is likely to contain secrets.
fn is_likely_secret_file(path: &str) -> bool {
    let secret_patterns = [
        ".env", ".env.local", ".env.production",
        "credentials", "credentials.json",
        "secrets", "secrets.json",
        ".pem", ".key", ".p12", ".pfx",
        "id_rsa", "id_ed25519",
        ".aws/credentials", ".ssh/",
        "password", "passwd",
    ];
    
    let path_lower = path.to_lowercase();
    secret_patterns.iter().any(|p| path_lower.contains(p))
}

/// Generate a diff of staged changes for commit message analysis.
fn generate_diff(repo: &Repository) -> Result<String> {
    let mut opts = git2::DiffOptions::new();
    opts.context_lines(3);

    // Check if we have a HEAD to diff against
    let diff = if repo.head().is_ok() {
        let head = repo.head()?.peel_to_tree()?;
        repo.diff_tree_to_index(Some(&head), None, Some(&mut opts))?
    } else {
        // Initial commit - just return empty diff, we'll analyze staged files instead
        return Ok(String::from("New files staged for initial commit"));
    };

    let mut result = String::new();
    diff.print(git2::DiffFormat::Patch, |delta, hunk, line| {
        if let Some(hunk) = hunk {
            let path_str = delta.new_file()
                .path()
                .and_then(|p| p.to_str())
                .unwrap_or("unknown");
            let _ = writeln!(result, "--- {} (lines {}-{})",
                path_str,
                hunk.old_start(),
                hunk.old_start() + hunk.old_lines()
            );
        }

        let content = String::from_utf8_lossy(line.content());
        match line.origin() {
            '+' => { let _ = writeln!(result, "+ {}", content.trim()); }
            '-' => { let _ = writeln!(result, "- {}", content.trim()); }
            ' ' => { let _ = writeln!(result, "  {}", content.trim()); }
            _ => {}
        }
        true
    })?;

    Ok(result)
}

/// Generate a commit message based on the diff.
fn generate_commit_message(diff: &str) -> Result<String> {
    // Analyze the diff to determine commit type and generate message
    let mut files_changed = Vec::new();
    let mut additions = 0;
    let mut deletions = 0;
    let mut has_tests = false;
    let mut has_docs = false;

    for line in diff.lines() {
        if line.starts_with("+++ b/") || line.starts_with("--- a/") {
            let path = line.trim_start_matches("+++ b/").trim_start_matches("--- a/");
            if !path.is_empty() {
                files_changed.push(path.to_string());
                if path.contains("test") || path.ends_with("_test.rs") {
                    has_tests = true;
                }
                if path.contains("doc") || path.ends_with(".md") {
                    has_docs = true;
                }
            }
        }
        if line.starts_with('+') && !line.starts_with("+++") {
            additions += 1;
        }
        if line.starts_with('-') && !line.starts_with("---") {
            deletions += 1;
        }
    }

    // Classify the change type
    let change_type = classify_change(&files_changed, additions, deletions, has_tests, has_docs);
    
    // Generate commit message
    let message = format_commit_message(&change_type, &files_changed, additions, deletions);

    Ok(message)
}

/// Classify the type of change based on the diff.
fn classify_change(
    files: &[String],
    additions: usize,
    deletions: usize,
    has_tests: bool,
    has_docs: bool,
) -> String {
    if has_docs && files.iter().all(|f| f.ends_with(".md") || f.contains("doc")) {
        return "docs".to_string();
    }
    
    if has_tests && files.iter().all(|f| f.contains("test")) {
        return "test".to_string();
    }

    if deletions > additions * 2 && deletions > 10 {
        return "refactor".to_string();
    }

    if files.iter().any(|f| f.contains("fix") || f.contains("bug")) {
        return "fix".to_string();
    }

    if additions > 100 {
        return "feature".to_string();
    }

    "chore".to_string()
}

/// Format the commit message.
fn format_commit_message(
    change_type: &str,
    files: &[String],
    additions: usize,
    deletions: usize,
) -> String {
    // Get a summary of changed files
    let file_summary = if files.len() == 1 {
        files[0].clone()
    } else if files.len() <= 3 {
        files.join(", ")
    } else {
        format!("{} files (including {})", files.len(), files[0])
    };

    // Create imperative verb based on change type
    let verb = match change_type {
        "fix" => "Fix",
        "feature" => "Add",
        "refactor" => "Refactor",
        "test" => "Add tests for",
        "docs" => "Update documentation for",
        _ => "Update",
    };

    let mut message = format!("{} {}\n\n", verb, file_summary);
    message.push_str(&format!("Changed {} files: +{} -{}\n", files.len(), additions, deletions));
    message.push_str("\nCo-Authored-By: Claude <noreply@anthropic.com>");

    message
}

/// Create the commit with the given message.
fn create_commit(repo: &Repository, message: &str) -> Result<String> {
    // Get the current signature
    let signature = repo.signature().unwrap_or_else(|_| {
        git2::Signature::now("Claude Code", "claude@local").unwrap()
    });

    // Get the current HEAD tree
    let tree_id = repo.index()?.write_tree()?;
    let tree = repo.find_tree(tree_id)?;
    
    // Get parent commit
    let parents = if let Ok(head) = repo.head() {
        vec![repo.find_commit(head.target().context("No HEAD target")?)?]
    } else {
        vec![] // Initial commit
    };

    // Create the commit
    let commit_oid = repo.commit(
        Some("HEAD"),
        &signature,
        &signature,
        message,
        &tree,
        &parents.iter().collect::<Vec<_>>(),
    )?;

    Ok(commit_oid.to_string()[..7].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn init_test_repo() -> (TempDir, Repository) {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        
        // Configure git user
        let mut config = repo.config().unwrap();
        config.set_str("user.name", "Test User").unwrap();
        config.set_str("user.email", "test@example.com").unwrap();
        
        (dir, repo)
    }

    #[test]
    fn test_is_likely_secret_file() {
        assert!(is_likely_secret_file(".env"));
        assert!(is_likely_secret_file("credentials.json"));
        assert!(is_likely_secret_file("id_rsa"));
        assert!(!is_likely_secret_file("src/main.rs"));
        assert!(!is_likely_secret_file("README.md"));
    }

    #[test]
    fn test_classify_change() {
        assert_eq!(classify_change(&["README.md".to_string()], 10, 0, false, true), "docs");
        assert_eq!(classify_change(&["src/test.rs".to_string()], 50, 5, true, false), "test");
        assert_eq!(classify_change(&["src/main.rs".to_string()], 5, 100, false, false), "refactor");
        assert_eq!(classify_change(&["src/feature.rs".to_string()], 150, 10, false, false), "feature");
        assert_eq!(classify_change(&["src/fix.rs".to_string()], 10, 5, false, false), "fix");
    }

    #[test]
    fn test_format_commit_message() {
        let msg = format_commit_message("feature", &["src/new.rs".to_string()], 100, 10);
        assert!(msg.contains("Add src/new.rs"));
        assert!(msg.contains("+100 -10"));
        assert!(msg.contains("Co-Authored-By"));
    }

    #[test]
    fn test_execute_commit_empty_repo() {
        let (dir, _repo) = init_test_repo();
        
        // Create a file
        fs::write(dir.path().join("test.txt"), "hello").unwrap();
        
        // Execute commit
        let result = execute_commit(dir.path(), Some("Initial commit")).unwrap();
        assert_eq!(result.message, "Initial commit");
        assert_eq!(result.files_changed, 1);
        assert_eq!(result.commit_hash.len(), 7);
    }
}
