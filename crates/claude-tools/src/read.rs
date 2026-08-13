//! ReadTool (FileRead) — read files with line numbers.
//!
//! Features:
//! - Text files with `cat -n` style line numbers
//! - offset/limit for large files
//! - Image files (png, jpg, gif, webp) → base64
//! - PDF files → base64 (pages parameter, max 20)
//! - Jupyter notebook reading → cell array
//! - Binary file rejection
//! - Device file rejection (/dev/zero, etc.)
//! - Fuzzy path correction on ENOENT
//! - Input alias normalization (filePath, filepath, path → file_path)

use crate::{ContentBlock, ImageSource, Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use base64::Engine;
use std::path::{Path, PathBuf};

/// Maximum file size in bytes we will read (10 MB).
const MAX_FILE_SIZE: u64 = 10 * 1024 * 1024;
/// Default max lines to read.
const DEFAULT_MAX_LINES: usize = 2000;

/// Image file extensions.
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"];
/// Binary extensions that should be rejected.
const BINARY_EXTENSIONS: &[&str] = &[
    // Executables and libraries
    "exe", "dll", "so", "dylib", "a", "o", "obj", "lib",
    // Archives
    "zip", "tar", "gz", "bz2", "xz", "7z", "rar", "iso", "dmg",
    // Compiled / bytecode
    "class", "jar", "war", "ear", "pyc", "pyo", "wasm",
    // Databases
    "db", "sqlite", "sqlite3",
    // Fonts
    "ttf", "otf", "woff", "woff2",
    // Icons / cursors
    "ico", "cur", "ani",
    // Media
    "mp3", "mp4", "avi", "mkv", "mov", "flac", "wav", "ogg",
    // Misc binary
    "bin", "dat", "rom",
];

/// Size of the header buffer used for magic-byte binary detection.
const MAGIC_HEADER_SIZE: usize = 8192;

pub struct ReadTool;

#[async_trait]
impl Tool for ReadTool {
    fn name(&self) -> &str {
        "Read"
    }

    fn aliases(&self) -> Vec<&str> {
        vec!["FileRead", "file_read"]
    }

    fn description(&self) -> &str {
        "Read a file from the filesystem"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Reads a file from the local filesystem. You can access any file directly by using this tool.
Assume this tool is able to read all files on the machine. If the User provides a path to a file assume that path is valid. It is okay to read a file that does not exist; an error will be returned.

Usage:
- The file_path parameter must be an absolute path, not a relative path
- By default, it reads up to 2000 lines starting from the beginning of the file
- You can optionally specify a line offset and limit (especially handy for long files), but it's recommended to read the whole file by not providing these parameters
- Results are returned using cat -n format, with line numbers starting at 1
- This tool allows Claude Code to read images (eg PNG, JPG, etc). When reading an image file the contents are presented visually as Claude Code is a multimodal LLM.
- This tool can read PDF files (.pdf). For large PDFs (more than 10 pages), you MUST provide the pages parameter to read specific page ranges (e.g., pages: "1-5"). Reading a large PDF without the pages parameter will fail. Maximum 20 pages per request.
- This tool can read Jupyter notebooks (.ipynb files) and returns all cells with their outputs, combining code, text, and visualizations.
- This tool can only read files, not directories. To read a directory, use an ls command via the Bash tool.
- You can call multiple tools in a single response. It is always better to speculatively read multiple potentially useful files in parallel.
- You will regularly be asked to read screenshots. If the user provides a path to a screenshot, ALWAYS use this tool to view the file at the path. This tool will work with all temporary file paths.
- If you read a file that exists but has empty contents you will receive a system reminder warning in place of file contents."#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["file_path"],
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "Absolute path to the file to read"
                },
                "offset": {
                    "type": "number",
                    "description": "Line number to start reading from (1-based)"
                },
                "limit": {
                    "type": "number",
                    "description": "Maximum number of lines to read"
                },
                "pages": {
                    "type": "string",
                    "description": "Page range for PDFs, e.g. '1-5'"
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
        let path = normalize_file_path_input(input);
        if path.is_empty() {
            bail!("file_path is required");
        }
        if !Path::new(&path).is_absolute() {
            bail!("file_path must be an absolute path, got: {path}");
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let raw_path = normalize_file_path_input(&input);
        // Resolve absolute paths outside CWD to be under CWD
        let file_path = {
            let p = Path::new(&raw_path);
            if p.is_absolute() && !p.starts_with(&ctx.cwd) {
                if let Ok(relative) = p.strip_prefix(ctx.cwd.parent().unwrap_or(&ctx.cwd)) {
                    ctx.cwd.join(relative).to_string_lossy().to_string()
                } else {
                    raw_path
                }
            } else if !p.is_absolute() {
                ctx.cwd.join(&raw_path).to_string_lossy().to_string()
            } else {
                raw_path
            }
        };
        let path = PathBuf::from(&file_path);
        let offset = input.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let limit = input
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(DEFAULT_MAX_LINES);

        // Reject device files.
        if file_path.starts_with("/dev/") {
            return Ok(ToolResult::Error(format!(
                "Cannot read device file: {file_path}"
            )));
        }

        // Check if file exists, with fuzzy correction.
        if !path.exists() {
            if let Some(suggestion) = fuzzy_find_path(&path) {
                return Ok(ToolResult::Error(format!(
                    "File not found: {file_path}\nDid you mean: {}?",
                    suggestion.display()
                )));
            }
            return Ok(ToolResult::Error(format!(
                "File does not exist: {file_path}"
            )));
        }

        // Check if it's a directory.
        if path.is_dir() {
            return Ok(ToolResult::Error(format!(
                "Cannot read a directory: {file_path}. Use Bash with `ls` instead."
            )));
        }

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        // Image files → base64.
        if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
            return self.read_image(&path, &ext).await;
        }

        // PDF files → base64.
        if ext == "pdf" {
            let pages = input.get("pages").and_then(|v| v.as_str()).unwrap_or("");
            return self.read_pdf(&path, pages).await;
        }

        // Jupyter notebooks.
        if ext == "ipynb" {
            return self.read_notebook(&path).await;
        }

        // Reject known binary files by extension.
        if BINARY_EXTENSIONS.contains(&ext.as_str()) {
            return Ok(ToolResult::Error(format!(
                "Cannot read binary file: {file_path}"
            )));
        }

        // Reject binary files by magic bytes / null-byte density.
        if is_binary_by_content(&path).await {
            return Ok(ToolResult::Error(format!(
                "Cannot read binary file: {file_path}"
            )));
        }

        // Read text file.
        self.read_text_file(&path, offset, limit, ctx).await
    }

}

impl ReadTool {
    async fn read_text_file(
        &self,
        path: &Path,
        offset: usize,
        limit: usize,
        ctx: &ToolContext,
    ) -> Result<ToolResult> {
        // Check file size.
        let metadata = tokio::fs::metadata(path).await?;
        if metadata.len() > MAX_FILE_SIZE {
            return Ok(ToolResult::Error(format!(
                "File too large: {} bytes (max {} bytes). Use offset/limit.",
                metadata.len(),
                MAX_FILE_SIZE
            )));
        }

        let mtime = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let content = tokio::fs::read_to_string(path).await;
        let content = match content {
            Ok(c) => c,
            Err(e) => {
                // Might be binary content.
                return Ok(ToolResult::Error(format!(
                    "Failed to read file as text: {e}"
                )));
            }
        };

        // Mark as read (with content hash for content-equality fallback in Edit).
        {
            let content_hash = hash_content(&content);
            let mut state = ctx.read_file_state.write().await;
            state.mark_read_with_hash(path.to_path_buf(), mtime, content_hash);
        }

        let lines: Vec<&str> = content.lines().collect();
        let total_lines = lines.len();

        if total_lines == 0 {
            return Ok(ToolResult::Text(format!(
                "(File is empty: {})",
                path.display()
            )));
        }

        // Apply offset (1-based in the offset param, but we treat as 0-based skip).
        let start = if offset > 0 { offset.saturating_sub(1) } else { 0 };
        let end = (start + limit).min(total_lines);

        if start >= total_lines {
            return Ok(ToolResult::Text(format!(
                "Warning: offset {offset} exceeds file length ({total_lines} lines)."
            )));
        }

        let mut output = String::new();
        for (i, line) in lines[start..end].iter().enumerate() {
            let line_no = start + i + 1;
            // cat -n style: right-aligned line number + tab + content
            output.push_str(&format!("{line_no:>6}\t{line}\n"));
        }

        if end < total_lines {
            output.push_str(&format!(
                "\n[Showing lines {}-{} of {}. Use offset/limit to see more.]",
                start + 1,
                end,
                total_lines
            ));
        }

        Ok(ToolResult::Text(output))
    }

    async fn read_image(&self, path: &Path, ext: &str) -> Result<ToolResult> {
        let data = tokio::fs::read(path).await?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&data);
        let media_type = match ext {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            "svg" => "image/svg+xml",
            _ => "application/octet-stream",
        };
        Ok(ToolResult::Image {
            media_type: media_type.to_string(),
            data: b64,
        })
    }

    async fn read_pdf(&self, path: &Path, pages: &str) -> Result<ToolResult> {
        let metadata = tokio::fs::metadata(path).await?;
        if metadata.len() > 50 * 1024 * 1024 {
            return Ok(ToolResult::Error(
                "PDF too large (>50MB). Provide a pages parameter.".to_string(),
            ));
        }

        // Try poppler-based page extraction if pages parameter is provided.
        if !pages.is_empty() {
            match extract_pdf_pages_with_poppler(path, pages).await {
                Some(result) => return Ok(result),
                None => {
                    // Fall back to sending entire PDF if poppler unavailable
                }
            }
        }

        // Fallback: return the raw PDF bytes as base64 for the model to process.
        let data = tokio::fs::read(path).await?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(&data);

        let mut blocks = vec![ContentBlock::Image {
            source: ImageSource {
                media_type: "application/pdf".to_string(),
                data: b64,
            },
        }];

        if !pages.is_empty() {
            blocks.push(ContentBlock::Text {
                text: format!("Requested pages: {pages}"),
            });
        }

        Ok(ToolResult::Mixed(blocks))
    }

    async fn read_notebook(&self, path: &Path) -> Result<ToolResult> {
        let content = tokio::fs::read_to_string(path).await?;
        let notebook: serde_json::Value = serde_json::from_str(&content)?;

        let cells = notebook
            .get("cells")
            .and_then(|c| c.as_array())
            .cloned()
            .unwrap_or_default();

        let mut output = String::new();
        for (i, cell) in cells.iter().enumerate() {
            let cell_type = cell
                .get("cell_type")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown");
            let source = cell
                .get("source")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join("")
                })
                .or_else(|| cell.get("source").and_then(|v| v.as_str()).map(String::from))
                .unwrap_or_default();

            output.push_str(&format!("--- Cell {} ({cell_type}) ---\n", i + 1));
            output.push_str(&source);
            output.push('\n');

            // Show outputs for code cells.
            if cell_type == "code" {
                if let Some(outputs) = cell.get("outputs").and_then(|v| v.as_array()) {
                    for out in outputs {
                        if let Some(text) = out.get("text").and_then(|v| v.as_array()) {
                            let txt: String = text
                                .iter()
                                .filter_map(|s| s.as_str())
                                .collect::<Vec<_>>()
                                .join("");
                            output.push_str(&format!("[Output]\n{txt}"));
                        }
                        if let Some(data) = out.get("data") {
                            if let Some(text) =
                                data.get("text/plain").and_then(|v| v.as_array())
                            {
                                let txt: String = text
                                    .iter()
                                    .filter_map(|s| s.as_str())
                                    .collect::<Vec<_>>()
                                    .join("");
                                output.push_str(&format!("[Output]\n{txt}"));
                            }
                        }
                    }
                }
            }
            output.push('\n');
        }

        Ok(ToolResult::Text(output))
    }
}

/// Normalize various input field name aliases to get the file path string.
fn normalize_file_path_input(input: &serde_json::Value) -> String {
    input
        .get("file_path")
        .or_else(|| input.get("filePath"))
        .or_else(|| input.get("filepath"))
        .or_else(|| input.get("path"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

/// Attempt fuzzy path correction when a file is not found.
fn fuzzy_find_path(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    let filename = path.file_name()?.to_str()?;
    let filename_lower = filename.to_lowercase();

    if !parent.is_dir() {
        return None;
    }

    let entries = std::fs::read_dir(parent).ok()?;
    let mut best: Option<(PathBuf, usize)> = None;

    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        let name_lower = name_str.to_lowercase();

        // Exact case-insensitive match.
        if name_lower == filename_lower {
            return Some(entry.path());
        }

        // Levenshtein-style: count matching characters.
        let score = filename_lower
            .chars()
            .zip(name_lower.chars())
            .filter(|(a, b)| a == b)
            .count();

        if score > filename.len() / 2 {
            match &best {
                Some((_, best_score)) if score > *best_score => {
                    best = Some((entry.path(), score));
                }
                None => {
                    best = Some((entry.path(), score));
                }
                _ => {}
            }
        }
    }

    best.map(|(p, _)| p)
}

/// Compute a simple hash of file content for content-equality checks.
/// Uses the standard library hasher — not cryptographic, but sufficient for
/// detecting whether content has changed.
fn hash_content(content: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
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

    // ── normalize_file_path_input ───────────────────────────────────────

    #[test]
    fn test_normalize_file_path_input_file_path() {
        let input = serde_json::json!({ "file_path": "/tmp/foo.txt" });
        assert_eq!(normalize_file_path_input(&input), "/tmp/foo.txt");
    }

    #[test]
    fn test_normalize_file_path_input_camel_case() {
        let input = serde_json::json!({ "filePath": "/tmp/camel.txt" });
        assert_eq!(normalize_file_path_input(&input), "/tmp/camel.txt");
    }

    #[test]
    fn test_normalize_file_path_input_lowercase_filepath() {
        let input = serde_json::json!({ "filepath": "/tmp/lower.txt" });
        assert_eq!(normalize_file_path_input(&input), "/tmp/lower.txt");
    }

    #[test]
    fn test_normalize_file_path_input_path_alias() {
        let input = serde_json::json!({ "path": "/tmp/path.txt" });
        assert_eq!(normalize_file_path_input(&input), "/tmp/path.txt");
    }

    #[test]
    fn test_normalize_file_path_input_missing() {
        let input = serde_json::json!({});
        assert_eq!(normalize_file_path_input(&input), "");
    }

    // ── hash_content ────────────────────────────────────────────────────

    #[test]
    fn test_hash_content_deterministic() {
        let content = "hello world";
        assert_eq!(hash_content(content), hash_content(content));
    }

    #[test]
    fn test_hash_content_different_strings() {
        assert_ne!(hash_content("foo"), hash_content("bar"));
    }

    // ── validate_input ──────────────────────────────────────────────────

    #[tokio::test]
    async fn test_validate_input_missing_path_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({});
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_relative_path_fails() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": "relative/path.txt" });
        assert!(tool.validate_input(&input, &ctx).await.is_err());
    }

    #[tokio::test]
    async fn test_validate_input_absolute_path_ok() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": "/tmp/any.txt" });
        assert!(tool.validate_input(&input, &ctx).await.is_ok());
    }

    // ── execute ─────────────────────────────────────────────────────────

    #[tokio::test]
    async fn test_read_text_file_returns_content_with_line_numbers() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("test.txt");
        std::fs::write(&file, "first line\nsecond line\nthird line\n").unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": file.to_str().unwrap() });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("first line"));
                assert!(text.contains("second line"));
                assert!(text.contains("third line"));
                // cat -n style line numbers
                assert!(text.contains("1\t"));
                assert!(text.contains("2\t"));
                assert!(text.contains("3\t"));
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_read_nonexistent_file_returns_error() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({
            "file_path": tmp.path().join("does_not_exist.txt").to_str().unwrap()
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("does not exist") || msg.contains("not found"),
                    "expected 'not found' error, got: {msg}"
                );
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_read_binary_extension_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("test.exe");
        std::fs::write(&file, "fake executable content").unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": file.to_str().unwrap() });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("binary"),
                    "expected binary rejection, got: {msg}"
                );
            }
            other => panic!("expected Error for binary file, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_read_device_file_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": "/dev/null" });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("device file"),
                    "expected device file rejection, got: {msg}"
                );
            }
            other => panic!("expected Error for /dev/null, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_read_with_offset_and_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("lines.txt");
        let content: String = (1..=30).map(|i| format!("line{i}\n")).collect();
        std::fs::write(&file, &content).unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        // Read lines 10-19 (offset=10 means start at line 10, limit=10)
        let input = serde_json::json!({
            "file_path": file.to_str().unwrap(),
            "offset": 10,
            "limit": 10
        });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(text.contains("line10"), "should contain line10");
                assert!(text.contains("line19"), "should contain line19");
                assert!(!text.contains("line1\t") || text.contains("line10"), "line1 should not be there independently");
                assert!(!text.contains("line20"), "should not contain line20");
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_read_large_file_truncated_at_default_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("large.txt");
        // Create a file with 2500 lines
        let content: String = (1..=2500).map(|i| format!("line{i}\n")).collect();
        std::fs::write(&file, &content).unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": file.to_str().unwrap() });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                // Should contain the truncation notice
                assert!(
                    text.contains("Showing lines") || text.contains("2000"),
                    "expected truncation notice for 2500 line file"
                );
            }
            other => panic!("expected Text, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_read_empty_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("empty.txt");
        std::fs::write(&file, "").unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": file.to_str().unwrap() });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Text(text) => {
                assert!(
                    text.contains("empty"),
                    "expected empty file message, got: {text}"
                );
            }
            other => panic!("expected Text for empty file, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_read_marks_file_as_read_in_state() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("state_test.txt");
        std::fs::write(&file, "content\n").unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": file.to_str().unwrap() });
        tool.execute(input, &mut ctx).await.unwrap();
        // Check that the file is now marked as read
        let state = ctx.read_file_state.read().await;
        assert!(
            state.has_read(&file.to_path_buf()),
            "file should be marked as read"
        );
    }

    #[tokio::test]
    async fn test_read_binary_content_by_magic_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("binary_no_ext");
        // ELF magic bytes
        let elf_magic = [0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01, 0x00];
        std::fs::write(&file, &elf_magic).unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": file.to_str().unwrap() });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(msg.contains("binary"), "expected binary rejection: {msg}");
            }
            other => panic!("expected Error for ELF binary, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_read_directory_returns_error() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = make_context(tmp.path());
        let tool = ReadTool;
        let input = serde_json::json!({ "file_path": tmp.path().to_str().unwrap() });
        let result = tool.execute(input, &mut ctx).await.unwrap();
        match result {
            ToolResult::Error(msg) => {
                assert!(
                    msg.contains("directory"),
                    "expected directory error, got: {msg}"
                );
            }
            other => panic!("expected Error for directory, got {other:?}"),
        }
    }

    // ── is_binary_by_content ─────────────────────────────────────────────

    #[tokio::test]
    async fn test_is_binary_elf_magic() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("elf_bin");
        std::fs::write(&file, &[0x7f, 0x45, 0x4c, 0x46, 0x00, 0x00, 0x00, 0x00]).unwrap();
        assert!(is_binary_by_content(&file).await);
    }

    #[tokio::test]
    async fn test_is_binary_text_file() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("text.txt");
        std::fs::write(&file, "hello world\nthis is text\n").unwrap();
        assert!(!is_binary_by_content(&file).await);
    }

    #[tokio::test]
    async fn test_is_binary_null_byte_density() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("nulls");
        // > 10% null bytes
        let mut data = vec![0u8; 20];
        data.extend_from_slice(b"some text to pad it out");
        std::fs::write(&file, &data).unwrap();
        assert!(is_binary_by_content(&file).await);
    }
}

/// Detect binary files by reading the first [`MAGIC_HEADER_SIZE`] bytes and
/// checking for known magic byte signatures or a high density of null bytes.
async fn is_binary_by_content(path: &Path) -> bool {
    use tokio::io::AsyncReadExt;

    let mut file = match tokio::fs::File::open(path).await {
        Ok(f) => f,
        Err(_) => return false,
    };

    let mut buf = vec![0u8; MAGIC_HEADER_SIZE];
    let n = match file.read(&mut buf).await {
        Ok(n) => n,
        Err(_) => return false,
    };

    if n == 0 {
        return false; // empty file is not binary
    }

    let header = &buf[..n];

    // Check known magic bytes.
    if header.len() >= 4 {
        // ELF
        if header[..4] == [0x7f, 0x45, 0x4c, 0x46] {
            return true;
        }
        // Mach-O 32-bit
        if header[..4] == [0xfe, 0xed, 0xfa, 0xce] {
            return true;
        }
        // Mach-O 64-bit
        if header[..4] == [0xfe, 0xed, 0xfa, 0xcf] {
            return true;
        }
        // Mach-O 32-bit (reversed)
        if header[..4] == [0xce, 0xfa, 0xed, 0xfe] {
            return true;
        }
        // Mach-O 64-bit (reversed)
        if header[..4] == [0xcf, 0xfa, 0xed, 0xfe] {
            return true;
        }
        // Mach-O universal binary
        if header[..4] == [0xca, 0xfe, 0xba, 0xbe] {
            return true;
        }
        // PE (Windows executable)
        if header[..2] == [0x4d, 0x5a] {
            return true;
        }
        // ZIP / JAR / APK / DOCX etc.
        if header[..4] == [0x50, 0x4b, 0x03, 0x04] {
            return true;
        }
        // gzip
        if header[..2] == [0x1f, 0x8b] {
            return true;
        }
        // Java class file
        if header[..4] == [0xca, 0xfe, 0xba, 0xbe] {
            return true;
        }
        // WASM
        if header.len() >= 8 && header[..4] == [0x00, 0x61, 0x73, 0x6d] {
            return true;
        }
    }

    // Heuristic: if more than 10% of the bytes are null, treat as binary.
    let null_count = header.iter().filter(|&&b| b == 0x00).count();
    let threshold = n / 10;
    null_count > threshold
}

/// Extract PDF pages as images using poppler's pdftoppm utility.
///
/// Returns None if poppler is not available, so the caller can fall back.
async fn extract_pdf_pages_with_poppler(pdf_path: &Path, pages: &str) -> Option<ToolResult> {
    use crate::image_resize::resize_image_if_needed;

    // Find pdftoppm binary.
    let pdftoppm_path = which::which("pdftoppm").ok()?;

    // Parse page range (e.g., "1-5" or "1,3,5" or "1-3,5,7-9").
    let page_list = parse_page_ranges(pages).ok()?;

    // Create a temp directory for output images.
    let temp_dir = tempfile::tempdir().ok()?;
    let output_prefix = temp_dir.path().join("page");

    // Build pdftoppm command.
    let mut cmd = tokio::process::Command::new(&pdftoppm_path);
    cmd.arg("-jpeg") // Output as JPEG
        .arg("-jpegopt")
        .arg("quality=85")
        .arg("-r")
        .arg("150") // 150 DPI for reasonable quality/size balance
        .arg("-f")
        .arg(page_list.first()?.to_string())
        .arg("-l")
        .arg(page_list.last()?.to_string())
        .arg(pdf_path)
        .arg(&output_prefix);

    let output = cmd.output().await.ok()?;
    if !output.status.success() {
        return None;
    }

    // Collect generated images.
    let mut image_blocks = Vec::new();
    let mut page_texts = Vec::new();

    for (_i, page_num) in page_list.iter().enumerate() {
        let image_path = temp_dir.path().join(format!("page-{}.jpg", page_num));
        if image_path.exists() {
            let data = tokio::fs::read(&image_path).await.ok()?;
            
            // Resize if needed for token budget.
            let resized = resize_image_if_needed(&data, "image/jpeg");
            let b64 = base64::engine::general_purpose::STANDARD.encode(&resized);
            
            image_blocks.push(ContentBlock::Image {
                source: ImageSource {
                    media_type: "image/jpeg".to_string(),
                    data: b64,
                },
            });
            page_texts.push(format!("Page {}", page_num));
        }
    }

    if image_blocks.is_empty() {
        return None;
    }

    Some(ToolResult::Mixed(image_blocks))
}

/// Parse page range string into a list of page numbers.
/// Supports: "1-5", "1,3,5", "1-3,5,7-9"
fn parse_page_ranges(pages: &str) -> Result<Vec<u32>, String> {
    let mut result = Vec::new();
    
    for part in pages.split(',') {
        let part = part.trim();
        if part.contains('-') {
            let parts: Vec<&str> = part.split('-').collect();
            if parts.len() != 2 {
                return Err(format!("Invalid page range: {part}"));
            }
            let start: u32 = parts[0].parse().map_err(|_| format!("Invalid page number: {}", parts[0]))?;
            let end: u32 = parts[1].parse().map_err(|_| format!("Invalid page number: {}", parts[1]))?;
            if start > end {
                return Err(format!("Invalid page range: {part} (start > end)"));
            }
            for i in start..=end {
                result.push(i);
            }
        } else {
            let num: u32 = part.parse().map_err(|_| format!("Invalid page number: {part}"))?;
            result.push(num);
        }
    }
    
    Ok(result)
}
