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
        "Reads a file from the local filesystem. Returns text with line numbers (cat -n format).\n\
         Supports images (base64), PDFs (pages param, max 20), and Jupyter notebooks.\n\
         By default reads up to 2000 lines from the start."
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
        let file_path = normalize_file_path_input(&input);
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
        // We return the raw PDF bytes as base64 for the model to process.
        let metadata = tokio::fs::metadata(path).await?;
        if metadata.len() > 50 * 1024 * 1024 {
            return Ok(ToolResult::Error(
                "PDF too large (>50MB). Provide a pages parameter.".to_string(),
            ));
        }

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
