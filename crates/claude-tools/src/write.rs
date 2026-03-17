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
        "Writes a file to the local filesystem.\n\
         Will overwrite existing files. For existing files, you must Read first.\n\
         Prefer Edit for modifications to existing files.\n\
         Creates parent directories automatically."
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
        if !Path::new(file_path).is_absolute() {
            bail!("file_path must be an absolute path");
        }
        if input.get("content").and_then(|v| v.as_str()).is_none() {
            bail!("content is required");
        }
        Ok(())
    }

    async fn execute(&self, mut input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        normalize_write_input(&mut input);
        let file_path = input["file_path"].as_str().unwrap_or("").to_string();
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

        // Normalize line endings based on what the file already uses, or platform default.
        let normalized_content = if is_existing {
            let old_content = tokio::fs::read_to_string(&path).await.unwrap_or_default();
            normalize_line_endings(&content, detect_line_ending(&old_content))
        } else {
            let platform_ending = if cfg!(target_os = "windows") {
                LineEnding::CrLf
            } else {
                LineEnding::Lf
            };
            normalize_line_endings(&content, platform_ending)
        };

        // Create parent directories.
        if let Some(parent) = path.parent() {
            if !parent.exists() {
                tokio::fs::create_dir_all(parent).await?;
            }
        }

        // Generate diff for existing files.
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

        // Write the file.
        tokio::fs::write(&path, &normalized_content).await?;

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
