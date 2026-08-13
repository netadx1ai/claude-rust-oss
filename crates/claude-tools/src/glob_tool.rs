//! GlobTool — file pattern matching.
//!
//! Features:
//! - File pattern matching using the `glob` crate
//! - Directory parameter (defaults to cwd)
//! - Results sorted by mtime (newest first)
//! - Capped at 100 files
//! - Respects permission deny rules

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::path::PathBuf;

/// Maximum number of results to return.
const MAX_RESULTS: usize = 100;

pub struct GlobTool;

#[async_trait]
impl Tool for GlobTool {
    fn name(&self) -> &str {
        "Glob"
    }

    fn description(&self) -> &str {
        "Fast file pattern matching"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"- Fast file pattern matching tool that works with any codebase size
- Supports glob patterns like "**/*.js" or "src/**/*.ts"
- Returns matching file paths sorted by modification time
- Use this tool when you need to find files by name patterns
- When you are doing an open ended search that may require multiple rounds of globbing and grepping, use the Agent tool instead
- You can call multiple tools in a single response. It is always better to speculatively perform multiple searches in parallel if they are potentially useful."#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["pattern"],
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Glob pattern to match files"
                },
                "path": {
                    "type": "string",
                    "description": "Directory to search in (defaults to cwd)"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn is_concurrency_safe(&self, _input: &serde_json::Value) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let pattern = input
            .get("pattern")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if pattern.is_empty() {
            bail!("pattern is required");
        }
        Ok(())
    }

    async fn execute(&self, mut input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        normalize_glob_input(&mut input);
        let pattern = input["pattern"].as_str().unwrap_or("").to_string();
        let search_dir = input
            .get("path")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .unwrap_or_else(|| ctx.cwd.clone());

        if !search_dir.is_dir() {
            return Ok(ToolResult::Error(format!(
                "Directory does not exist: {}",
                search_dir.display()
            )));
        }

        // Try ripgrep-based file discovery first (respects .gitignore, matches JS behavior).
        match execute_with_ripgrep(&pattern, &search_dir, &ctx.denied_path_patterns).await {
            Some(result) => Ok(result),
            None => {
                // Fallback to glob crate if rg is not available.
                execute_with_glob_crate(&pattern, &search_dir, &ctx.denied_path_patterns)
            }
        }
    }
}

/// Rename a camelCase or alternative key to the canonical snake_case key.
/// Only inserts if the target key is not already present.
fn normalize_alias(input: &mut serde_json::Value, from: &str, to: &str) {
    if let Some(val) = input.as_object_mut().and_then(|o| o.remove(from)) {
        input.as_object_mut().unwrap().entry(to).or_insert(val);
    }
}

/// Normalize all input parameter aliases for the Glob tool.
///
/// Supports aliases matching the JS Claude Code implementation:
/// - noIgnore → no_ignore (camelCase)
/// - directory → path
fn normalize_glob_input(input: &mut serde_json::Value) {
    normalize_alias(input, "noIgnore", "no_ignore");
    
    // Path alias: directory → path
    if let Some(obj) = input.as_object_mut() {
        if let Some(val) = obj.remove("directory") {
            obj.entry("path").or_insert(val);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReadFileState, Tool, ToolContext};
    use claude_permissions::checker::PermissionChecker;
    use claude_permissions::PermissionMode;
    use std::collections::HashMap;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use tokio::sync::RwLock;

    fn make_context(cwd: &std::path::Path) -> ToolContext {
        ToolContext {
            cwd: cwd.to_path_buf(),
            permission_checker: Arc::new(PermissionChecker::new(
                PermissionMode::BypassPermissions,
                vec![],
            )),
            abort_signal: Arc::new(AtomicBool::new(false)),
            read_file_state: Arc::new(RwLock::new(ReadFileState::default())),
            background_tasks: Arc::new(RwLock::new(HashMap::new())),
            session_id: "test-session".to_string(),
            os: "test".to_string(),
            shell: "bash".to_string(),
            preferred_shell: None,
            agent_spawner: None,
            subagent_manager: None,
            team_name: None,
            denied_path_patterns: vec![],
            mcp_manager: None,
            mcp_subscriptions: Arc::new(RwLock::new(HashMap::new())),
            token_saver: false,
            skill_registry: None,
            hook_runner: Arc::new(claude_skills::hooks::HookRunner::empty()),
            user_question_tx: None,
            live_permission_mode: None,
            plugins: None,
            background_completion_tx: None,
            background_status_tx: None,
            parent_conversation_snapshot: None,
            memory_backend: None,
            oauth_access_token: None,
            org_uuid: None,
            api_base_url: None,
        }
    }

    // ── validate_input ───────────────────────────────────────────────────

    #[tokio::test]
    async fn test_validate_input_empty_pattern_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = GlobTool;
        let input = serde_json::json!({ "pattern": "" });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_valid_pattern_ok() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = GlobTool;
        let input = serde_json::json!({ "pattern": "**/*.rs" });
        assert!(tool.validate_input(&input, &ctx).await.is_ok());
    }

    // ── execute_with_glob_crate (via execute) ────────────────────────────

    #[tokio::test]
    async fn test_glob_matches_rs_files() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("alpha.rs"), "fn main() {}").unwrap();
        std::fs::write(tmp.path().join("beta.rs"), "fn foo() {}").unwrap();
        std::fs::write(tmp.path().join("gamma.txt"), "plain text").unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GlobTool;
        let input = serde_json::json!({
            "pattern": "*.rs",
            "path": tmp.path().to_str().unwrap()
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("alpha.rs"), "should contain alpha.rs");
                assert!(text.contains("beta.rs"), "should contain beta.rs");
                assert!(!text.contains("gamma.txt"), "should not contain gamma.txt");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_glob_no_matches_returns_message() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("file.txt"), "content").unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GlobTool;
        let input = serde_json::json!({
            "pattern": "*.rs",
            "path": tmp.path().to_str().unwrap()
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(
                    text.contains("No files matched"),
                    "expected 'No files matched', got: {text}"
                );
            }
            other => panic!("expected Text for no match, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_glob_recursive_pattern() {
        let tmp = tempfile::tempdir().unwrap();
        let subdir = tmp.path().join("subdir");
        std::fs::create_dir(&subdir).unwrap();
        std::fs::write(subdir.join("nested.rs"), "fn nested() {}").unwrap();
        std::fs::write(tmp.path().join("top.rs"), "fn top() {}").unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GlobTool;
        let input = serde_json::json!({
            "pattern": "**/*.rs",
            "path": tmp.path().to_str().unwrap()
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("top.rs"), "should find top.rs");
                assert!(text.contains("nested.rs"), "should find nested.rs");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_glob_nonexistent_directory_returns_error() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = GlobTool;
        let input = serde_json::json!({
            "pattern": "*.rs",
            "path": tmp.path().join("nonexistent").to_str().unwrap()
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("does not exist") || msg.contains("Directory"),
                    "expected directory error, got: {msg}"
                );
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_glob_defaults_to_cwd() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("cwd_file.rs"), "fn cwd() {}").unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GlobTool;
        // No "path" key — should default to cwd
        let input = serde_json::json!({ "pattern": "*.rs" });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("cwd_file.rs"), "should find cwd_file.rs");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }
}

/// Execute file discovery using `rg --files --hidden --glob '<pattern>'`.
/// Returns `None` if ripgrep is not available, so the caller can fall back.
async fn execute_with_ripgrep(
    pattern: &str,
    search_dir: &PathBuf,
    denied_patterns: &[String],
) -> Option<ToolResult> {
    let rg_path = which::which("rg").ok()?;

    let mut cmd = tokio::process::Command::new(&rg_path);
    cmd.arg("--files")
        .arg("--hidden")
        .arg("--glob")
        .arg(pattern)
        .arg("--glob")
        .arg("!.git")
        .arg("--glob")
        .arg("!.svn")
        .arg("--glob")
        .arg("!.hg");

    // Exclude denied path patterns from permission rules.
    for denied in denied_patterns {
        cmd.arg("--glob").arg(format!("!{denied}"));
    }

    let output = cmd
        .current_dir(search_dir)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .ok()?;

    // rg --files returns exit code 1 when no matches; that's not an error.
    if !output.status.success() && output.status.code() != Some(1) {
        return None; // Fall back to glob crate on unexpected errors.
    }

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    if stdout.trim().is_empty() {
        return Some(ToolResult::Text(format!(
            "No files matched pattern: {pattern}"
        )));
    }

    // Collect files and sort by mtime (newest first).
    let mut files: Vec<(PathBuf, std::time::SystemTime)> = stdout
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let path = search_dir.join(line);
            let mtime = path
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            (path, mtime)
        })
        .collect();

    files.sort_by(|a, b| b.1.cmp(&a.1));

    let total = files.len();
    let capped = total > MAX_RESULTS;
    let files: Vec<_> = files.into_iter().take(MAX_RESULTS).collect();

    let mut result = String::new();
    for (path, _) in &files {
        result.push_str(&path.display().to_string());
        result.push('\n');
    }

    if capped {
        result.push_str(&format!("\n[Showing {MAX_RESULTS} of {total} matches]"));
    }

    Some(ToolResult::Text(result.trim_end().to_string()))
}

/// Fallback file discovery using the `ignore` crate (respects .gitignore).
fn execute_with_glob_crate(
    pattern: &str,
    search_dir: &PathBuf,
    denied_patterns: &[String],
) -> Result<ToolResult> {
    // Build a glob pattern matcher for the user-supplied pattern.
    let glob_pattern = match glob::Pattern::new(pattern) {
        Ok(p) => p,
        Err(e) => {
            return Ok(ToolResult::Error(format!("Invalid glob pattern: {e}")));
        }
    };

    // Compile denied patterns into glob matchers for filtering.
    let deny_matchers: Vec<glob::Pattern> = denied_patterns
        .iter()
        .filter_map(|p| glob::Pattern::new(p).ok())
        .collect();

    // Walk the directory tree respecting .gitignore via the ignore crate.
    let walker = ignore::WalkBuilder::new(search_dir)
        .standard_filters(true)
        .hidden(false) // include hidden files (like ripgrep --hidden)
        .build();

    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };

        let path = entry.path().to_path_buf();
        if !path.is_file() {
            continue;
        }

        // Match against the glob pattern using just the filename or relative path.
        let rel = path
            .strip_prefix(search_dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .to_string();

        // Match against both the relative path and the basename.
        let basename = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();

        let matches = glob_pattern.matches(&rel)
            || glob_pattern.matches(&basename)
            || glob_pattern.matches(&path.display().to_string());

        if !matches {
            continue;
        }

        // Skip files matching denied patterns.
        let path_str = path.display().to_string();
        if deny_matchers.iter().any(|m| m.matches(&path_str)) {
            continue;
        }

        let mtime = path
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(std::time::UNIX_EPOCH);
        files.push((path, mtime));
    }

    files.sort_by(|a, b| b.1.cmp(&a.1));

    let total = files.len();
    let capped = total > MAX_RESULTS;
    let files: Vec<_> = files.into_iter().take(MAX_RESULTS).collect();

    if files.is_empty() {
        return Ok(ToolResult::Text(format!(
            "No files matched pattern: {pattern}"
        )));
    }

    let mut output = String::new();
    for (path, _) in &files {
        output.push_str(&path.display().to_string());
        output.push('\n');
    }

    if capped {
        output.push_str(&format!("\n[Showing {MAX_RESULTS} of {total} matches]"));
    }

    Ok(ToolResult::Text(output.trim_end().to_string()))
}
