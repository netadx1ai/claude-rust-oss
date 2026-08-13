//! GrepTool — search file contents using ripgrep.
//!
//! Features:
//! - Execute system ripgrep binary
//! - All rg flags: -B, -A, -C, -n, -i, --type, --glob, -U (multiline)
//! - Three output modes: content, files_with_matches, count
//! - head_limit and offset for pagination
//! - Results sorted by mtime for files_with_matches mode

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::path::PathBuf;

pub struct GrepTool;

#[async_trait]
impl Tool for GrepTool {
    fn name(&self) -> &str {
        "Grep"
    }

    fn description(&self) -> &str {
        "Search file contents using ripgrep"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"A powerful search tool built on ripgrep

  Usage:
  - ALWAYS use Grep for search tasks. NEVER invoke `grep` or `rg` as a Bash command. The Grep tool has been optimized for correct permissions and access.
  - Supports full regex syntax (e.g., "log.*Error", "function\s+\w+")
  - Filter files with glob parameter (e.g., "*.js", "**/*.tsx") or type parameter (e.g., "js", "py", "rust")
  - Output modes: "content" shows matching lines, "files_with_matches" shows only file paths (default), "count" shows match counts
  - Use Agent tool for open-ended searches requiring multiple rounds
  - Pattern syntax: Uses ripgrep (not grep) - literal braces need escaping (use `interface\{\}` to find `interface{}` in Go code)
  - Multiline matching: By default patterns match within single lines only. For cross-line patterns like `struct \{[\s\S]*?field`, use `multiline: true`"#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["pattern"],
            "properties": {
                "pattern": {
                    "type": "string",
                    "description": "Regex pattern to search for"
                },
                "path": {
                    "type": "string",
                    "description": "File or directory to search in (defaults to cwd)"
                },
                "glob": {
                    "type": "string",
                    "description": "Glob pattern to filter files"
                },
                "type": {
                    "type": "string",
                    "description": "File type to search (e.g. js, py, rust)"
                },
                "output_mode": {
                    "type": "string",
                    "enum": ["content", "files_with_matches", "count"],
                    "description": "Output mode (default: files_with_matches)"
                },
                "-A": {
                    "type": "number",
                    "description": "Lines after each match"
                },
                "-B": {
                    "type": "number",
                    "description": "Lines before each match"
                },
                "-C": {
                    "type": "number",
                    "description": "Context lines (alias for context)"
                },
                "context": {
                    "type": "number",
                    "description": "Lines before and after each match"
                },
                "-n": {
                    "type": "boolean",
                    "description": "Show line numbers (default true)"
                },
                "-i": {
                    "type": "boolean",
                    "description": "Case insensitive search"
                },
                "multiline": {
                    "type": "boolean",
                    "description": "Enable multiline matching"
                },
                "head_limit": {
                    "type": "number",
                    "description": "Limit output to first N entries"
                },
                "offset": {
                    "type": "number",
                    "description": "Skip first N entries"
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
        // Normalize input parameter aliases (JS parity).
        normalize_grep_input(&mut input);

        let pattern = input["pattern"].as_str().unwrap_or("").to_string();
        let search_path = input
            .get("path")
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .unwrap_or_else(|| ctx.cwd.clone());
        let output_mode = input
            .get("output_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("files_with_matches");
        let head_limit = input
            .get("head_limit")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let offset = input
            .get("offset")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;

        // Find ripgrep binary.
        let rg_path = find_ripgrep()?;

        // Build command.
        let mut cmd = tokio::process::Command::new(&rg_path);

        // Output mode flags.
        match output_mode {
            "files_with_matches" => {
                cmd.arg("--files-with-matches");
            }
            "count" => {
                cmd.arg("--count");
            }
            "content" | _ => {
                // Show line numbers by default for content mode.
                let show_line_numbers = input
                    .get("-n")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                if show_line_numbers {
                    cmd.arg("--line-number");
                }
            }
        }

        // Context flags (only for content mode).
        if output_mode == "content" {
            if let Some(context) = input
                .get("-C")
                .or_else(|| input.get("context"))
                .and_then(|v| v.as_u64())
            {
                cmd.arg("-C").arg(context.to_string());
            } else {
                if let Some(before) = input.get("-B").and_then(|v| v.as_u64()) {
                    cmd.arg("-B").arg(before.to_string());
                }
                if let Some(after) = input.get("-A").and_then(|v| v.as_u64()) {
                    cmd.arg("-A").arg(after.to_string());
                }
            }
        }

        // Case insensitive.
        if input.get("-i").and_then(|v| v.as_bool()).unwrap_or(false) {
            cmd.arg("--ignore-case");
        }

        // Multiline.
        if input
            .get("multiline")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            cmd.arg("--multiline").arg("--multiline-dotall");
        }

        // File type filter.
        if let Some(file_type) = input.get("type").and_then(|v| v.as_str()) {
            cmd.arg("--type").arg(file_type);
        }

        // Glob filter — split on whitespace so "*.js *.ts" becomes two --glob args.
        // Also handles single globs like "*.{js,ts}" without splitting.
        if let Some(glob_pat) = input.get("glob").and_then(|v| v.as_str()) {
            let parts: Vec<&str> = glob_pat.split_whitespace().collect();
            if parts.len() > 1 {
                for part in parts {
                    cmd.arg("--glob").arg(part);
                }
            } else {
                cmd.arg("--glob").arg(glob_pat);
            }
        }

        // Limit line length to prevent excessively long lines consuming tokens.
        cmd.arg("--max-columns").arg("500");

        // Search hidden files (dotfiles), matching JS behavior.
        cmd.arg("--hidden");

        // Exclude VCS directories.
        cmd.arg("--glob").arg("!.git");
        cmd.arg("--glob").arg("!.svn");
        cmd.arg("--glob").arg("!.hg");

        // Exclude denied path patterns from permission rules.
        for denied in &ctx.denied_path_patterns {
            cmd.arg("--glob").arg(format!("!{denied}"));
        }

        // Pattern and path.
        cmd.arg("--").arg(&pattern).arg(&search_path);

        // Execute.
        cmd.stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let output = cmd.output().await?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        // ripgrep returns exit code 1 for "no matches" which is not an error.
        if !output.status.success() && output.status.code() != Some(1) {
            return Ok(ToolResult::Error(format!(
                "ripgrep error (exit {}): {stderr}",
                output.status.code().unwrap_or(-1)
            )));
        }

        if stdout.is_empty() {
            return Ok(ToolResult::Text("No matches found.".to_string()));
        }

        // Convert absolute paths to relative paths from cwd for cleaner output.
        let stdout = make_paths_relative(&stdout, &ctx.cwd);

        // For files_with_matches mode, sort by mtime.
        let result_text = if output_mode == "files_with_matches" {
            sort_files_by_mtime(&stdout)
        } else {
            stdout
        };

        // Apply offset and head_limit.
        let lines: Vec<&str> = result_text.lines().collect();
        let total_lines = lines.len();

        let start = offset.min(total_lines);
        let end = if head_limit > 0 {
            (start + head_limit).min(total_lines)
        } else {
            total_lines
        };

        let result: String = lines[start..end].join("\n");

        if head_limit > 0 && end < total_lines {
            Ok(ToolResult::Text(format!(
                "{result}\n\n[Showing {}-{} of {total_lines} entries]",
                start + 1,
                end
            )))
        } else {
            Ok(ToolResult::Text(result))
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

    /// Returns true if ripgrep is available; used to skip tests gracefully.
    fn rg_available() -> bool {
        which::which("rg").is_ok()
            || ["/usr/local/bin/rg", "/usr/bin/rg", "/opt/homebrew/bin/rg"]
                .iter()
                .any(|p| std::path::Path::new(p).exists())
    }

    // ── make_paths_relative ──────────────────────────────────────────────

    #[test]
    fn test_make_paths_relative_strips_prefix() {
        let cwd = std::path::Path::new("/home/user/project");
        let output = "/home/user/project/src/main.rs\n/home/user/project/src/lib.rs\n";
        let result = make_paths_relative(output, cwd);
        assert!(result.contains("src/main.rs"));
        assert!(result.contains("src/lib.rs"));
        assert!(!result.contains("/home/user/project/src/main.rs"));
    }

    #[test]
    fn test_make_paths_relative_outside_cwd_unchanged() {
        let cwd = std::path::Path::new("/home/user/project");
        let output = "/etc/hosts\n";
        let result = make_paths_relative(output, cwd);
        assert!(result.contains("/etc/hosts"));
    }

    // ── sort_files_by_mtime ──────────────────────────────────────────────

    #[test]
    fn test_sort_files_by_mtime_empty() {
        let result = sort_files_by_mtime("");
        assert_eq!(result.trim(), "");
    }

    // ── validate_input ───────────────────────────────────────────────────

    #[tokio::test]
    async fn test_validate_input_empty_pattern_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({ "pattern": "" });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_valid_pattern_ok() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({ "pattern": "hello" });
        assert!(tool.validate_input(&input, &ctx).await.is_ok());
    }

    // ── execute ──────────────────────────────────────────────────────────

    #[tokio::test]
    async fn test_grep_content_mode_finds_match() {
        if !rg_available() {
            eprintln!("Skipping grep test: ripgrep not available");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("target.txt"),
            "apple\nbanana\ncherry\n",
        )
        .unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({
            "pattern": "banana",
            "path": tmp.path().to_str().unwrap(),
            "output_mode": "content"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("banana"), "expected 'banana' in output, got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_grep_files_with_matches_mode() {
        if !rg_available() {
            eprintln!("Skipping grep test: ripgrep not available");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("match.txt"), "hello world\n").unwrap();
        std::fs::write(tmp.path().join("no_match.txt"), "no content\n").unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({
            "pattern": "hello",
            "path": tmp.path().to_str().unwrap(),
            "output_mode": "files_with_matches"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("match.txt"), "should find match.txt, got: {text}");
                assert!(!text.contains("no_match.txt"), "should not find no_match.txt");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_grep_count_mode() {
        if !rg_available() {
            eprintln!("Skipping grep test: ripgrep not available");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("count_test.txt"),
            "cat\ndog\ncat\nbird\ncat\n",
        )
        .unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({
            "pattern": "cat",
            "path": tmp.path().to_str().unwrap(),
            "output_mode": "count"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("3") || text.contains("count_test.txt"),
                    "expected count output, got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_grep_case_insensitive() {
        if !rg_available() {
            eprintln!("Skipping grep test: ripgrep not available");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("ci.txt"), "Hello World\n").unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({
            "pattern": "hello",
            "path": tmp.path().to_str().unwrap(),
            "output_mode": "content",
            "-i": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("Hello World"), "case-insensitive match should find it, got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_grep_no_matches_returns_no_matches() {
        if !rg_available() {
            eprintln!("Skipping grep test: ripgrep not available");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("empty_search.txt"), "some text here\n").unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({
            "pattern": "xyzzy_not_present_12345",
            "path": tmp.path().to_str().unwrap()
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(
                    text.contains("No matches"),
                    "expected 'No matches', got: {text}"
                );
            }
            other => panic!("expected Text for no matches, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_grep_context_lines() {
        if !rg_available() {
            eprintln!("Skipping grep test: ripgrep not available");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("ctx.txt"),
            "before1\nbefore2\ntarget_line\nafter1\nafter2\n",
        )
        .unwrap();

        let mut ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({
            "pattern": "target_line",
            "path": tmp.path().to_str().unwrap(),
            "output_mode": "content",
            "-C": 2
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("target_line"), "should contain target_line");
                assert!(text.contains("before2"), "should contain context before");
                assert!(text.contains("after1"), "should contain context after");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_grep_head_limit_pagination() {
        if !rg_available() {
            eprintln!("Skipping grep test: ripgrep not available");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        // Create multiple files that all match
        for i in 0..5 {
            std::fs::write(
                tmp.path().join(format!("file{i}.txt")),
                "search_term here\n",
            )
            .unwrap();
        }

        let mut ctx = make_context(tmp.path());
        let tool = GrepTool;
        let input = serde_json::json!({
            "pattern": "search_term",
            "path": tmp.path().to_str().unwrap(),
            "output_mode": "files_with_matches",
            "head_limit": 2
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                // Should only show 2 entries plus a note
                let file_lines: Vec<&str> = text.lines()
                    .filter(|l| l.ends_with(".txt"))
                    .collect();
                assert!(file_lines.len() <= 2, "head_limit should cap at 2, got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }
}

/// Find the ripgrep binary.
fn find_ripgrep() -> Result<PathBuf> {
    // Try the PATH first.
    if let Ok(path) = which::which("rg") {
        return Ok(path);
    }

    // Common locations.
    let candidates = [
        "/usr/local/bin/rg",
        "/usr/bin/rg",
        "/opt/homebrew/bin/rg",
    ];
    for candidate in candidates {
        let path = PathBuf::from(candidate);
        if path.exists() {
            return Ok(path);
        }
    }

    bail!("ripgrep (rg) not found. Install it with: brew install ripgrep")
}

/// Sort file paths by modification time (newest first).
fn sort_files_by_mtime(files_output: &str) -> String {
    let mut files: Vec<(String, std::time::SystemTime)> = files_output
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let path = PathBuf::from(line);
            let mtime = path
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .unwrap_or(std::time::UNIX_EPOCH);
            (line.to_string(), mtime)
        })
        .collect();

    files.sort_by(|a, b| b.1.cmp(&a.1));

    files
        .into_iter()
        .map(|(name, _)| name)
        .collect::<Vec<_>>()
        .join("\n")
}

/// Convert absolute paths in ripgrep output to paths relative to cwd.
///
/// Handles both `files_with_matches` (plain paths) and `content` mode
/// (paths followed by `:line:` or `-line-`).
fn make_paths_relative(output: &str, cwd: &std::path::Path) -> String {
    let cwd_prefix = format!("{}/", cwd.display());
    output
        .lines()
        .map(|line| {
            if line.starts_with(&cwd_prefix) {
                line.strip_prefix(&cwd_prefix).unwrap_or(line).to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Normalize input parameter aliases for the Grep tool.
///
/// Supports aliases matching the JS Claude Code implementation:
/// - c → -C, C → -C, a → -A, A → -A, b → -B, B → -B
/// - n → -n, i → -i
/// - include → glob, regex → pattern, search → pattern
/// - directory → path
fn normalize_grep_input(input: &mut serde_json::Value) {
    let Some(obj) = input.as_object_mut() else { return };
    
    // Context aliases: c, C → -C
    if let Some(val) = obj.remove("c") {
        obj.entry("-C").or_insert(val);
    }
    if let Some(val) = obj.remove("C") {
        obj.entry("-C").or_insert(val);
    }
    
    // After context: a → -A, A → -A
    if let Some(val) = obj.remove("a") {
        obj.entry("-A").or_insert(val);
    }
    if let Some(val) = obj.remove("A") {
        obj.entry("-A").or_insert(val);
    }
    
    // Before context: b → -B, B → -B
    if let Some(val) = obj.remove("b") {
        obj.entry("-B").or_insert(val);
    }
    if let Some(val) = obj.remove("B") {
        obj.entry("-B").or_insert(val);
    }
    
    // Line numbers: n → -n
    if let Some(val) = obj.remove("n") {
        obj.entry("-n").or_insert(val);
    }
    
    // Case insensitive: i → -i
    if let Some(val) = obj.remove("i") {
        obj.entry("-i").or_insert(val);
    }
    
    // Pattern aliases: regex, search → pattern
    if let Some(val) = obj.remove("regex") {
        obj.entry("pattern").or_insert(val);
    }
    if let Some(val) = obj.remove("search") {
        obj.entry("pattern").or_insert(val);
    }
    
    // Glob alias: include → glob
    if let Some(val) = obj.remove("include") {
        obj.entry("glob").or_insert(val);
    }
    
    // Path alias: directory → path
    if let Some(val) = obj.remove("directory") {
        obj.entry("path").or_insert(val);
    }
}
