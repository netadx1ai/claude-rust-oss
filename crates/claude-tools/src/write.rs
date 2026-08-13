//! WriteTool (FileWrite) — create or overwrite files.
//!
//! Features:
//! - File create/overwrite
//! - Must-have-read-first check for existing files
//! - External modification detection
//! - Line ending normalization (auto-detect platform)
//! - Parent directory creation
//! - Patch generation for updates

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use similar::TextDiff;
use std::path::{Path, PathBuf};

pub struct WriteTool;

#[async_trait]
impl Tool for WriteTool {
    fn name(&self) -> &str {
        "Write"
    }

    fn aliases(&self) -> Vec<&str> {
        vec!["FileWrite", "file_write"]
    }

    fn description(&self) -> &str {
        "Write content to a file (create or overwrite)"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Writes a file to the local filesystem.

Usage:
- This tool will overwrite the existing file if there is one at the provided path.
- If this is an existing file, you MUST use the Read tool first to read the file's contents. This tool will fail if you did not read the file first.
- Prefer the Edit tool for modifying existing files — it only sends the diff. Only use this tool to create new files or for complete rewrites.
- NEVER create documentation files (*.md) or README files unless explicitly requested by the User.
- Only use emojis if the user explicitly requests it. Avoid writing emojis to files unless asked."#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["file_path", "content"],
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "Absolute path to the file to write"
                },
                "content": {
                    "type": "string",
                    "description": "The content to write to the file"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let mut input = input.clone();
        normalize_write_input(&mut input);
        let file_path = input
            .get("file_path")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if file_path.is_empty() {
            bail!("file_path is required");
        }
        // Relative paths are resolved against cwd in execute()
        // (A2A mode sends project-relative paths like "src/App.tsx")
        if input.get("content").and_then(|v| v.as_str()).is_none() {
            bail!("content is required");
        }
        Ok(())
    }

    async fn execute(&self, mut input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        normalize_write_input(&mut input);
        let raw_path = input["file_path"].as_str().unwrap_or("").to_string();
        // Resolve paths against cwd. Absolute paths outside cwd are rewritten
        // to be under cwd to prevent writes to unexpected locations.
        let file_path = if Path::new(&raw_path).is_absolute() {
            let abs = PathBuf::from(&raw_path);
            if abs.starts_with(&ctx.cwd) {
                raw_path
            } else if let Ok(relative) = abs.strip_prefix(ctx.cwd.parent().unwrap_or(&ctx.cwd)) {
                // Path is under the parent of CWD (e.g., workspace root) — resolve under CWD
                ctx.cwd.join(relative).to_string_lossy().to_string()
            } else {
                raw_path
            }
        } else {
            ctx.cwd.join(&raw_path).to_string_lossy().to_string()
        };
        let content = input["content"].as_str().unwrap_or("").to_string();
        let path = PathBuf::from(&file_path);

        let is_existing = path.exists();

        // For existing files, must have read first.
        if is_existing {
            let state = ctx.read_file_state.read().await;
            if !state.has_read(&path) {
                return Ok(ToolResult::Error(format!(
                    "File already exists. You must Read it before overwriting: {file_path}"
                )));
            }

            // Check for external modification.
            let metadata = tokio::fs::metadata(&path).await?;
            let current_mtime = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);

            if let Some(last_mtime) = state.last_mtime(&path) {
                if current_mtime != last_mtime {
                    return Ok(ToolResult::Error(format!(
                        "File has been modified externally since last read: {file_path}. \
                         Please Read it again."
                    )));
                }
            }
        }

        // For existing files, detect encoding and line ending from raw bytes.
        let (file_encoding, normalized_content) = if is_existing {
            let raw_bytes = tokio::fs::read(&path).await.unwrap_or_default();
            let encoding = detect_encoding(&raw_bytes);
            // Decode to string for line-ending detection (strip BOM for read).
            let old_str = match encoding {
                FileEncoding::Utf16Le => {
                    let words: Vec<u16> = raw_bytes[2..]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&words).to_string()
                }
                FileEncoding::Utf16Be => {
                    let words: Vec<u16> = raw_bytes[2..]
                        .chunks_exact(2)
                        .map(|c| u16::from_be_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16_lossy(&words).to_string()
                }
                FileEncoding::Utf8Bom => {
                    String::from_utf8_lossy(&raw_bytes[3..]).to_string()
                }
                FileEncoding::Utf8 => String::from_utf8_lossy(&raw_bytes).to_string(),
            };
            let line_ending = detect_line_ending(&old_str);
            let nc = normalize_line_endings(&content, line_ending);
            (encoding, nc)
        } else {
            let platform_ending = if cfg!(target_os = "windows") {
                LineEnding::CrLf
            } else {
                LineEnding::Lf
            };
            (FileEncoding::Utf8, normalize_line_endings(&content, platform_ending))
        };

        // Create parent directories.
        if let Some(parent) = path.parent() {
            if !parent.exists() {
                tokio::fs::create_dir_all(parent).await?;
            }
        }

        // Generate diff for existing files (compare as UTF-8 text).
        let diff_msg = if is_existing {
            let old_content = tokio::fs::read_to_string(&path).await.unwrap_or_default();
            let diff = TextDiff::from_lines(&old_content, &normalized_content);
            let mut diff_str = String::new();
            for hunk in diff.unified_diff().context_radius(3).iter_hunks() {
                diff_str.push_str(&format!("{hunk}"));
            }
            if diff_str.is_empty() {
                "(no changes)".to_string()
            } else {
                format!("--- {file_path}\n+++ {file_path}\n{diff_str}")
            }
        } else {
            format!("(new file: {} bytes)", normalized_content.len())
        };

        // Write the file, preserving the original encoding for existing files.
        let write_bytes = encode_with_encoding(&normalized_content, file_encoding);
        tokio::fs::write(&path, &write_bytes).await?;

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

        let action = if is_existing { "Updated" } else { "Created" };
        Ok(ToolResult::Text(format!(
            "{action} file: {file_path}\n\n{diff_msg}"
        )))
    }

}

// ---------------------------------------------------------------------------
// Encoding detection
// ---------------------------------------------------------------------------

/// File byte encoding detected from a BOM prefix.
#[derive(Debug, Clone, Copy, PartialEq)]
enum FileEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

/// Detect the encoding of a file's raw bytes by inspecting the BOM.
fn detect_encoding(bytes: &[u8]) -> FileEncoding {
    if bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF {
        return FileEncoding::Utf8Bom;
    }
    if bytes.len() >= 2 {
        if bytes[0] == 0xFF && bytes[1] == 0xFE {
            return FileEncoding::Utf16Le;
        }
        if bytes[0] == 0xFE && bytes[1] == 0xFF {
            return FileEncoding::Utf16Be;
        }
    }
    FileEncoding::Utf8
}

/// Encode `content` (a UTF-8 Rust string) into bytes using the given file
/// encoding, adding the appropriate BOM where required.
fn encode_with_encoding(content: &str, encoding: FileEncoding) -> Vec<u8> {
    match encoding {
        FileEncoding::Utf8 => content.as_bytes().to_vec(),
        FileEncoding::Utf8Bom => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(content.as_bytes());
            v
        }
        FileEncoding::Utf16Le => {
            let mut v = vec![0xFF, 0xFE]; // BOM
            for unit in content.encode_utf16() {
                v.push((unit & 0xFF) as u8);
                v.push((unit >> 8) as u8);
            }
            v
        }
        FileEncoding::Utf16Be => {
            let mut v = vec![0xFE, 0xFF]; // BOM
            for unit in content.encode_utf16() {
                v.push((unit >> 8) as u8);
                v.push((unit & 0xFF) as u8);
            }
            v
        }
    }
}

// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum LineEnding {
    Lf,
    CrLf,
}

/// Detect the dominant line ending in a string.
fn detect_line_ending(content: &str) -> LineEnding {
    let crlf_count = content.matches("\r\n").count();
    let lf_count = content.matches('\n').count() - crlf_count;
    if crlf_count > lf_count {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    }
}

/// Rename a camelCase or alternative key to the canonical snake_case key.
/// Only inserts if the target key is not already present.
fn normalize_alias(input: &mut serde_json::Value, from: &str, to: &str) {
    if let Some(val) = input.as_object_mut().and_then(|o| o.remove(from)) {
        input.as_object_mut().unwrap().entry(to).or_insert(val);
    }
}

/// Normalize all input parameter aliases for the Write tool.
fn normalize_write_input(input: &mut serde_json::Value) {
    normalize_alias(input, "filePath", "file_path");
    normalize_alias(input, "filepath", "file_path");
    normalize_alias(input, "path", "file_path");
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

    // ── detect_encoding ──────────────────────────────────────────────────

    #[test]
    fn test_detect_encoding_utf8() {
        assert_eq!(detect_encoding(b"hello"), FileEncoding::Utf8);
    }

    #[test]
    fn test_detect_encoding_utf8_bom() {
        assert_eq!(detect_encoding(b"\xEF\xBB\xBFhello"), FileEncoding::Utf8Bom);
    }

    #[test]
    fn test_detect_encoding_utf16le() {
        assert_eq!(detect_encoding(b"\xFF\xFEhello"), FileEncoding::Utf16Le);
    }

    #[test]
    fn test_detect_encoding_utf16be() {
        assert_eq!(detect_encoding(b"\xFE\xFFhello"), FileEncoding::Utf16Be);
    }

    // ── detect_line_ending ───────────────────────────────────────────────

    #[test]
    fn test_detect_line_ending_lf() {
        let result = detect_line_ending("a\nb\nc\n");
        assert!(matches!(result, LineEnding::Lf));
    }

    #[test]
    fn test_detect_line_ending_crlf() {
        let result = detect_line_ending("a\r\nb\r\nc\r\n");
        assert!(matches!(result, LineEnding::CrLf));
    }

    // ── normalize_line_endings ───────────────────────────────────────────

    #[test]
    fn test_normalize_line_endings_lf() {
        let result = normalize_line_endings("a\r\nb\r\n", LineEnding::Lf);
        assert_eq!(result, "a\nb\n");
    }

    #[test]
    fn test_normalize_line_endings_crlf() {
        let result = normalize_line_endings("a\nb\n", LineEnding::CrLf);
        assert_eq!(result, "a\r\nb\r\n");
    }

    // ── validate_input ───────────────────────────────────────────────────

    #[tokio::test]
    async fn test_validate_input_missing_file_path_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = WriteTool;
        let input = serde_json::json!({ "content": "hello" });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_missing_content_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = WriteTool;
        let input = serde_json::json!({ "file_path": "/tmp/test.txt" });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_relative_path_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = WriteTool;
        let input = serde_json::json!({
            "file_path": "relative/path.txt",
            "content": "hello"
        });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    // ── execute ──────────────────────────────────────────────────────────

    #[tokio::test]
    async fn test_write_new_file_creates_it() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("new_file.txt");
        let mut ctx = make_context(tmp.path());
        let tool = WriteTool;

        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "content": "hello from write test\n"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("Created file"), "got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
        let content = std::fs::read_to_string(&file).unwrap();
        assert_eq!(content, "hello from write test\n");
    }

    #[tokio::test]
    async fn test_write_empty_content_creates_empty_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("empty.txt");
        let mut ctx = make_context(tmp.path());
        let tool = WriteTool;

        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "content": ""
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(_) => {}
            other => panic!("expected Text, got {other:?}"),
        }
        assert!(file.exists());
        let content = std::fs::read_to_string(&file).unwrap();
        assert_eq!(content, "");
    }

    #[tokio::test]
    async fn test_write_existing_without_read_first_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("existing.txt");
        std::fs::write(&file, "original content\n").unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = WriteTool;

        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "content": "overwritten\n"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("must Read") || msg.contains("Read it"),
                    "expected read-first error, got: {msg}"
                );
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_write_overwrites_existing_after_read() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("overwrite_test.txt");
        std::fs::write(&file, "original content\n").unwrap();
        let mut ctx = make_context(tmp.path());

        // Mark as read first
        {
            let metadata = std::fs::metadata(&file).unwrap();
            let mtime = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let mut state = ctx.read_file_state.write().await;
            state.mark_read(file.clone(), mtime);
        }

        let tool = WriteTool;
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "content": "new content\n"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("Updated file"), "got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
        let content = std::fs::read_to_string(&file).unwrap();
        assert_eq!(content, "new content\n");
    }

    #[tokio::test]
    async fn test_write_creates_parent_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a").join("b").join("c").join("deep.txt");
        let mut ctx = make_context(tmp.path());
        let tool = WriteTool;

        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "content": "deep content\n"
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("Created file"), "got: {text}");
            }
            other => panic!("expected Text, got {other:?}"),
        }
        assert!(file.exists());
        let content = std::fs::read_to_string(&file).unwrap();
        assert_eq!(content, "deep content\n");
    }

    #[tokio::test]
    async fn test_write_marks_file_as_read() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("mark_read.txt");
        let mut ctx = make_context(tmp.path());
        let tool = WriteTool;

        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "content": "test\n"
        });
        tool.execute(input, &mut ctx).await.unwrap();
        let state = ctx.read_file_state.read().await;
        assert!(
            state.has_read(&file.to_path_buf()),
            "file should be marked as read after write"
        );
    }
}

/// Normalize line endings to the specified style.
fn normalize_line_endings(content: &str, ending: LineEnding) -> String {
    match ending {
        LineEnding::Lf => content.replace("\r\n", "\n"),
        LineEnding::CrLf => {
            // First normalize to LF, then convert to CRLF.
            let lf = content.replace("\r\n", "\n");
            lf.replace('\n', "\r\n")
        }
    }
}
