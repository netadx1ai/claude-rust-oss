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
        "Performs exact string replacements in files.\n\
         You must Read the file first before editing.\n\
         The old_string must be unique unless replace_all is true.\n\
         Preserves exact indentation from the file."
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
        if !Path::new(file_path).is_absolute() {
            bail!("file_path must be an absolute path");
        }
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
        let file_path = input["file_path"].as_str().unwrap_or("").to_string();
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
