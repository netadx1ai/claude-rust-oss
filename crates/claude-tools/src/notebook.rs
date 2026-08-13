//! NotebookEditTool — Jupyter notebook editing.
//!
//! Features:
//! - Jupyter notebook JSON parsing
//! - Cell CRUD: replace, insert, delete
//! - cell_id, cell_type, new_source parameters

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::path::PathBuf;

pub struct NotebookEditTool;

#[async_trait]
impl Tool for NotebookEditTool {
    fn name(&self) -> &str {
        "NotebookEdit"
    }

    fn description(&self) -> &str {
        "Edit Jupyter notebook cells"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Edit Jupyter notebook (.ipynb) files.

Usage:
- Operations: replace cell content, insert new cell, delete cell
- Uses cell_id (0-based cell index), cell_type (code/markdown/raw), and new_source
- ALWAYS read the notebook first using the Read tool before editing
- When replacing a cell, provide the complete new content — partial updates are not supported
- Use the Read tool to check current cell contents and indices before editing"#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["file_path", "operation"],
            "properties": {
                "file_path": {
                    "type": "string",
                    "description": "Absolute path to the .ipynb file"
                },
                "operation": {
                    "type": "string",
                    "enum": ["replace", "insert", "delete"],
                    "description": "The operation to perform"
                },
                "cell_id": {
                    "type": "number",
                    "description": "0-based cell index"
                },
                "cell_type": {
                    "type": "string",
                    "enum": ["code", "markdown", "raw"],
                    "description": "Cell type for insert/replace"
                },
                "new_source": {
                    "type": "string",
                    "description": "New cell content for insert/replace"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let file_path = input
            .get("file_path")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if file_path.is_empty() {
            bail!("file_path is required");
        }
        if !file_path.ends_with(".ipynb") {
            bail!("file must be a Jupyter notebook (.ipynb)");
        }
        let operation = input
            .get("operation")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !["replace", "insert", "delete"].contains(&operation) {
            bail!("operation must be one of: replace, insert, delete");
        }
        if operation != "delete" {
            if input.get("new_source").and_then(|v| v.as_str()).is_none() {
                bail!("new_source is required for {operation} operation");
            }
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let file_path = input["file_path"].as_str().unwrap_or("").to_string();
        let operation = input["operation"].as_str().unwrap_or("").to_string();
        let cell_id = input
            .get("cell_id")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let cell_type = input
            .get("cell_type")
            .and_then(|v| v.as_str())
            .unwrap_or("code")
            .to_string();
        let new_source = input
            .get("new_source")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let path = PathBuf::from(&file_path);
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
                    "You must Read the notebook before editing: {file_path}"
                )));
            }
        }

        // Parse the notebook.
        let content = tokio::fs::read_to_string(&path).await?;
        let mut notebook: serde_json::Value = serde_json::from_str(&content)?;

        let cells = notebook
            .get_mut("cells")
            .and_then(|v| v.as_array_mut())
            .ok_or_else(|| anyhow::anyhow!("Invalid notebook: missing cells array"))?;

        match operation.as_str() {
            "replace" => {
                if cell_id >= cells.len() {
                    return Ok(ToolResult::Error(format!(
                        "cell_id {cell_id} out of range (notebook has {} cells)",
                        cells.len()
                    )));
                }
                // Build source as array of lines (notebook format).
                let source_lines: Vec<serde_json::Value> = new_source
                    .lines()
                    .enumerate()
                    .map(|(i, line)| {
                        let total = new_source.lines().count();
                        if i < total - 1 {
                            serde_json::Value::String(format!("{line}\n"))
                        } else {
                            serde_json::Value::String(line.to_string())
                        }
                    })
                    .collect();

                cells[cell_id]["source"] = serde_json::Value::Array(source_lines);
                cells[cell_id]["cell_type"] = serde_json::Value::String(cell_type.clone());
            }
            "insert" => {
                let insert_idx = cell_id.min(cells.len());
                let source_lines: Vec<serde_json::Value> = new_source
                    .lines()
                    .enumerate()
                    .map(|(i, line)| {
                        let total = new_source.lines().count();
                        if i < total - 1 {
                            serde_json::Value::String(format!("{line}\n"))
                        } else {
                            serde_json::Value::String(line.to_string())
                        }
                    })
                    .collect();

                let new_cell = serde_json::json!({
                    "cell_type": cell_type,
                    "source": source_lines,
                    "metadata": {},
                    "outputs": [],
                    "execution_count": null
                });

                cells.insert(insert_idx, new_cell);
            }
            "delete" => {
                if cell_id >= cells.len() {
                    return Ok(ToolResult::Error(format!(
                        "cell_id {cell_id} out of range (notebook has {} cells)",
                        cells.len()
                    )));
                }
                cells.remove(cell_id);
            }
            _ => {
                return Ok(ToolResult::Error(format!(
                    "Unknown operation: {operation}"
                )));
            }
        }

        // Write the notebook back.
        let output = serde_json::to_string_pretty(&notebook)?;
        tokio::fs::write(&path, &output).await?;

        // Update mtime.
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

        let cell_count = notebook
            .get("cells")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);

        Ok(ToolResult::Text(format!(
            "Notebook {operation}: cell {cell_id} in {file_path} ({cell_count} cells total)"
        )))
    }

}
