//! EditTool (FileEdit) — exact string replacement in files.
//!
//! Features:
//! - Exact string replacement (old_string → new_string)
//! - Uniqueness check (or `replace_all` flag)
//! - Must-have-read-first check via ReadFileState
//! - External modification detection (mtime check)
//! - Patch generation (unified diff hunks)
//! - Caseless matching fallback
//! - Whitespace normalization hints
//! - Git diff generation

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use similar::TextDiff;
use std::path::{Path, PathBuf};

pub struct EditTool;

#[async_trait]
impl Tool for EditTool {
    fn name(&self) -> &str {
        "Edit"
    }

    fn aliases(&self) -> Vec<&str> {
        vec!["FileEdit", "file_edit"]
    }

    fn description(&self) -> &str {
        "Perform exact string replacements in files"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Performs exact string replacements in files.

Usage:
- You must use your `Read` tool at least once in the conversation before editing. This tool will error if you attempt an edit without reading the file.
- When editing text from Read tool output, ensure you preserve the exact indentation (tabs/spaces) as it appears AFTER the line number prefix. The line number prefix format is: spaces + line number + tab. Everything after that tab is the actual file content to match. Never include any part of the line number prefix in the old_string or new_string.
- ALWAYS prefer editing existing files in the codebase. NEVER write new files unless explicitly required.
- Only use emojis if the user explicitly requests it. Avoid adding emojis to files unless asked.
- The edit will FAIL if `old_string` is not unique in the file. Either provide a larger string with more surrounding context to make it unique or use `replace_all` to change every instance of `old_string`.
- Use `replace_all` for replacing and renaming strings across the file. This parameter is useful if you want to rename a variable for instance."#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["file_path", "old_string", "new_string"],
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "Absolute path to the file to modify"
                },
                "old_string": {
                    "type": "string",
                    "description": "The exact text to replace"
                },
                "new_string": {
                    "type": "string",
                    "description": "The replacement text"
                },
                "replace_all": {
                    "type": "boolean",
                    "description": "Replace all occurrences (default false)",
                    "default": false
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let mut input = input.clone();
        normalize_edit_input(&mut input);
        let file_path = input
            .get("file_path")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if file_path.is_empty() {
            bail!("file_path is required");
        }
        // Relative paths are resolved against cwd in execute()
        let old_string = input
            .get("old_string")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let new_string = input
            .get("new_string")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if old_string == new_string {
            bail!("old_string and new_string must be different");
        }
        Ok(())
    }

    async fn execute(&self, mut input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        normalize_edit_input(&mut input);
        let raw_path = input["file_path"].as_str().unwrap_or("").to_string();
        let file_path = if std::path::Path::new(&raw_path).is_absolute() {
            raw_path
        } else {
            ctx.cwd.join(&raw_path).to_string_lossy().to_string()
        };
        let old_string = input["old_string"].as_str().unwrap_or("").to_string();
        let new_string = input["new_string"].as_str().unwrap_or("").to_string();
        let replace_all = input
            .get("replace_all")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let path = PathBuf::from(&file_path);

        // Check file exists.
        if !path.exists() {
            return Ok(ToolResult::Error(format!(
                "File does not exist: {file_path}"
            )));
        }

        // Must have read first.
        {
            let state = ctx.read_file_state.read().await;
            if !state.has_read(&path) {
                return Ok(ToolResult::Error(format!(
                    "You must Read the file before editing it: {file_path}"
                )));
            }
        }

        // Check for external modification.
        let metadata = tokio::fs::metadata(&path).await?;
        let current_mtime = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        // Read the raw file bytes to detect line ending style.
        let raw_bytes = tokio::fs::read(&path).await?;
        let uses_crlf = detect_crlf(&raw_bytes);
        let content = String::from_utf8_lossy(&raw_bytes).to_string();

        {
            let state = ctx.read_file_state.read().await;
            if let Some(last_mtime) = state.last_mtime(&path) {
                if current_mtime != last_mtime {
                    // Mtime changed — but the content may be identical (e.g. editor
                    // saved without changes, or a build system touched the file).
                    // Fall back to comparing content hashes before rejecting.
                    let current_hash = content_hash(&content);
                    let content_matches = state
                        .last_content_hash(&path)
                        .map(|h| h == current_hash)
                        .unwrap_or(false);

                    if !content_matches {
                        return Ok(ToolResult::Error(format!(
                            "File has been modified externally since last read: {file_path}. \
                             Please Read it again."
                        )));
                    }
                    // Content is identical despite different mtime — allow the edit.
                }
            }
        }

        // Count occurrences.
        let count = content.matches(&old_string).count();

        if count == 0 {
            // Try case-insensitive match to give a helpful hint.
            let content_lower = content.to_lowercase();
            let old_lower = old_string.to_lowercase();
            let ci_count = content_lower.matches(&old_lower).count();

            if ci_count > 0 {
                return Ok(ToolResult::Error(format!(
                    "old_string not found in file (found {ci_count} case-insensitive match(es)). \
                     Check the exact casing and whitespace."
                )));
            }

            // Try with normalized whitespace.
            let content_normalized = normalize_whitespace(&content);
            let old_normalized = normalize_whitespace(&old_string);
            if content_normalized.contains(&old_normalized) {
                return Ok(ToolResult::Error(
                    "old_string not found in file. The text exists with different whitespace. \
                     Check indentation (tabs vs spaces) and trailing whitespace."
                        .to_string(),
                ));
            }

            return Ok(ToolResult::Error(format!(
                "old_string not found in file: {file_path}"
            )));
        }

        if count > 1 && !replace_all {
            return Ok(ToolResult::Error(format!(
                "old_string appears {count} times in the file. \
                 Provide more context to make it unique, or set replace_all to true."
            )));
        }

        // Perform replacement.
        let new_content = if replace_all {
            content.replace(&old_string, &new_string)
        } else {
            content.replacen(&old_string, &new_string, 1)
        };

        // Preserve original line ending style.
        let new_content = preserve_line_endings(&new_content, uses_crlf);

        // Generate diff.
        let diff = generate_unified_diff(&file_path, &content, &new_content);

        // Write back.
        tokio::fs::write(&path, &new_content).await?;

        // Update mtime in read state.
        let new_metadata = tokio::fs::metadata(&path).await?;
        let new_mtime = new_metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        {
            let mut state = ctx.read_file_state.write().await;
            state.mark_read(path, new_mtime);
        }

        let replaced = if replace_all { count } else { 1 };
        Ok(ToolResult::Text(format!(
            "Replaced {replaced} occurrence(s) in {file_path}\n\n{diff}"
        )))
    }

}

/// Generate a unified diff between old and new content.
fn generate_unified_diff(filename: &str, old: &str, new: &str) -> String {
    let diff = TextDiff::from_lines(old, new);
    let mut output = String::new();
    output.push_str(&format!("--- {filename}\n+++ {filename}\n"));

    for hunk in diff.unified_diff().context_radius(3).iter_hunks() {
        output.push_str(&format!("{hunk}"));
    }

    output
}

/// Rename a camelCase or alternative key to the canonical snake_case key.
/// Only inserts if the target key is not already present.
fn normalize_alias(input: &mut serde_json::Value, from: &str, to: &str) {
    if let Some(val) = input.as_object_mut().and_then(|o| o.remove(from)) {
        input.as_object_mut().unwrap().entry(to).or_insert(val);
    }
}

/// Normalize all input parameter aliases for the Edit tool.
fn normalize_edit_input(input: &mut serde_json::Value) {
    normalize_alias(input, "filePath", "file_path");
    normalize_alias(input, "filepath", "file_path");
    normalize_alias(input, "path", "file_path");
    normalize_alias(input, "oldString", "old_string");
    normalize_alias(input, "newString", "new_string");
    normalize_alias(input, "replaceAll", "replace_all");
}

/// Compute a simple hash of file content for content-equality checks.
fn content_hash(content: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

/// Detect whether a file uses CRLF line endings.
///
/// Returns `true` if the file contains more CRLF sequences than bare LF sequences,
/// indicating it is a CRLF file.
fn detect_crlf(bytes: &[u8]) -> bool {
    let mut crlf_count = 0usize;
    let mut bare_lf_count = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' {
            if i > 0 && bytes[i - 1] == b'\r' {
                crlf_count += 1;
            } else {
                bare_lf_count += 1;
            }
        }
        i += 1;
    }
    crlf_count > 0 && crlf_count >= bare_lf_count
}

/// Ensure the result text uses the correct line ending style.
///
/// If the original file used CRLF, convert any bare LF in the result to CRLF.
/// If the original file used LF, convert any CRLF in the result to LF.
fn preserve_line_endings(content: &str, uses_crlf: bool) -> String {
    if uses_crlf {
        // First normalize to LF, then convert to CRLF.
        let lf_only = content.replace("\r\n", "\n");
        lf_only.replace('\n', "\r\n")
    } else {
        // Ensure no stray CRLF.
        content.replace("\r\n", "\n")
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

    /// Helper: write a file and mark it as read in the context.
    async fn write_and_mark_read(ctx: &mut ToolContext, path: &std::path::Path, content: &str) {
        std::fs::write(path, content).unwrap();
        let metadata = std::fs::metadata(path).unwrap();
        let mtime = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut state = ctx.read_file_state.write().await;
        state.mark_read(path.to_path_buf(), mtime);
    }

    // ── detect_crlf ─────────────────────────────────────────────────────

    #[test]
    fn test_detect_crlf_lf_only() {
        let data = b"line1\nline2\nline3\n";
        assert!(!detect_crlf(data));
    }

    #[test]
    fn test_detect_crlf_crlf() {
        let data = b"line1\r\nline2\r\nline3\r\n";
        assert!(detect_crlf(data));
    }

    #[test]
    fn test_detect_crlf_mixed_prefers_crlf() {
        // More CRLF than bare LF
        let data = b"a\r\nb\r\nc\r\nd\ne\n";
        assert!(detect_crlf(data));
    }

    #[test]
    fn test_detect_crlf_empty() {
        assert!(!detect_crlf(b""));
    }

    // ── preserve_line_endings ───────────────────────────────────────────

    #[test]
    fn test_preserve_line_endings_lf() {
        let result = preserve_line_endings("a\nb\nc\n", false);
        assert_eq!(result, "a\nb\nc\n");
    }

    #[test]
    fn test_preserve_line_endings_crlf() {
        let result = preserve_line_endings("a\nb\nc\n", true);
        assert_eq!(result, "a\r\nb\r\nc\r\n");
    }

    #[test]
    fn test_preserve_line_endings_lf_strips_crlf() {
        let result = preserve_line_endings("a\r\nb\r\n", false);
        assert_eq!(result, "a\nb\n");
    }

    // ── normalize_whitespace ─────────────────────────────────────────────

    #[test]
    fn test_normalize_whitespace_collapses_spaces() {
        let result = normalize_whitespace("hello   world");
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_normalize_whitespace_collapses_tabs() {
        let result = normalize_whitespace("hello\t\tworld");
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_normalize_whitespace_no_change_single_spaces() {
        let result = normalize_whitespace("hello world");
        assert_eq!(result, "hello world");
    }

    // ── content_hash ─────────────────────────────────────────────────────

    #[test]
    fn test_content_hash_deterministic() {
        let s = "some content";
        assert_eq!(content_hash(s), content_hash(s));
    }

    #[test]
    fn test_content_hash_different_content() {
        assert_ne!(content_hash("foo"), content_hash("bar"));
    }

    // ── validate_input ──────────────────────────────────────────────────

    #[tokio::test]
    async fn test_validate_input_same_old_new_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": "/tmp/test.txt",
            "old_string": "same",
            "new_string": "same"
        });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_relative_path_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": "relative.txt",
            "old_string": "old",
            "new_string": "new"
        });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    // ── execute ─────────────────────────────────────────────────────────

    #[tokio::test]
    async fn test_edit_basic_replacement() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("edit_test.txt");
        let mut ctx = make_context(tmp.path());
        write_and_mark_read(&mut ctx, &file, "Hello World\nGoodbye World\n").await;

        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "old_string": "Hello World",
            "new_string": "Hello Rust"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("Replaced 1 occurrence"), "got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
        let content = std::fs::read_to_string(&file).unwrap();
        assert!(content.contains("Hello Rust"));
        assert!(content.contains("Goodbye World"));
        assert!(!content.contains("Hello World"));
    }

    #[tokio::test]
    async fn test_edit_old_string_not_found() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("not_found.txt");
        let mut ctx = make_context(tmp.path());
        write_and_mark_read(&mut ctx, &file, "some content here\n").await;

        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "old_string": "does not exist",
            "new_string": "replacement"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("not found"),
                    "expected 'not found', got: {msg}"
                );
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_edit_multiple_occurrences_without_replace_all_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("multi.txt");
        let mut ctx = make_context(tmp.path());
        write_and_mark_read(&mut ctx, &file, "foo bar foo baz foo\n").await;

        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "old_string": "foo",
            "new_string": "qux"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("3 times") || msg.contains("times"),
                    "expected multiple occurrences error, got: {msg}"
                );
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_edit_replace_all() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("replace_all.txt");
        let mut ctx = make_context(tmp.path());
        write_and_mark_read(&mut ctx, &file, "cat cat cat\n").await;

        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "old_string": "cat",
            "new_string": "dog",
            "replace_all": true
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("Replaced 3 occurrence"), "got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
        let content = std::fs::read_to_string(&file).unwrap();
        assert_eq!(content, "dog dog dog\n");
    }

    #[tokio::test]
    async fn test_edit_file_does_not_exist() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("nonexistent.txt");
        let mut ctx = make_context(tmp.path());

        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "old_string": "anything",
            "new_string": "replaced"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("does not exist"),
                    "expected file not found error, got: {msg}"
                );
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_edit_without_read_first_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("no_read.txt");
        std::fs::write(&file, "content here\n").unwrap();
        let mut ctx = make_context(tmp.path());
        // Intentionally NOT marking as read

        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "old_string": "content here",
            "new_string": "new content"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("must Read") || msg.contains("read"),
                    "expected read-first error, got: {msg}"
                );
            }
            other => panic!("expected Error for no-read-first, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_edit_result_includes_diff() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("diff_test.txt");
        let mut ctx = make_context(tmp.path());
        write_and_mark_read(&mut ctx, &file, "line1\nline2\nline3\n").await;

        let tool = EditTool;
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "old_string": "line2",
            "new_string": "lineX"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                // Unified diff format includes --- and +++
                assert!(text.contains("---") || text.contains("+++") || text.contains("-line2") || text.contains("+lineX"),
                    "expected diff in output, got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_edit_camel_case_aliases() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("alias_test.txt");
        let mut ctx = make_context(tmp.path());
        write_and_mark_read(&mut ctx, &file, "original text\n").await;

        let tool = EditTool;
        // Use camelCase aliases
        let input = serde_json::json!({
            "filePath": file.to_str().unwrap(),
            "oldString": "original text",
            "newString": "modified text"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("Replaced 1 occurrence"), "got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }
}

/// Normalize whitespace for comparison: collapse runs of spaces/tabs.
fn normalize_whitespace(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut prev_ws = false;
    for ch in s.chars() {
        if ch == ' ' || ch == '\t' {
            if !prev_ws {
                result.push(' ');
                prev_ws = true;
            }
        } else {
            result.push(ch);
            prev_ws = false;
        }
    }
    result
}
