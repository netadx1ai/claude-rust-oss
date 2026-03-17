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
        "Fast file pattern matching tool.\n\
         Supports glob patterns like \"**/*.js\" or \"src/**/*.ts\".\n\
         Returns matching file paths sorted by modification time (newest first).\n\
         Capped at 100 results."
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

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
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

/// Fallback file discovery using the `glob` crate (does NOT respect .gitignore).
fn execute_with_glob_crate(
    pattern: &str,
    search_dir: &PathBuf,
    denied_patterns: &[String],
) -> Result<ToolResult> {
    let full_pattern = if pattern.starts_with('/') || pattern.starts_with('.') {
        pattern.to_string()
    } else {
        format!("{}/{}", search_dir.display(), pattern)
    };

    let entries = match glob::glob(&full_pattern) {
        Ok(paths) => paths,
        Err(e) => {
            return Ok(ToolResult::Error(format!("Invalid glob pattern: {e}")));
        }
    };

    // Compile denied patterns into glob matchers for filtering.
    let deny_matchers: Vec<glob::Pattern> = denied_patterns
        .iter()
        .filter_map(|p| glob::Pattern::new(p).ok())
        .collect();

    let mut files: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    for entry in entries {
        match entry {
            Ok(path) => {
                if path.is_file() {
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
            }
            Err(_) => continue,
        }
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
