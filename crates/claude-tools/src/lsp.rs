//! LSP tool — Language Server Protocol operations.
//!
//! Placeholder that returns "LSP not configured" until an LSP client
//! is wired up.

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;

// ---------------------------------------------------------------------------
// LSP
// ---------------------------------------------------------------------------

pub struct LspTool;

#[async_trait]
impl Tool for LspTool {
    fn name(&self) -> &str {
        "LSP"
    }

    fn description(&self) -> &str {
        "Language Server Protocol operations"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Perform Language Server Protocol operations such as go-to-definition,\n\
         find-references, hover, diagnostics, etc.\n\n\
         Requires a running LSP server for the target language."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["action"],
            "properties": {
                "action": {
                    "type": "string",
                    "description": "The LSP action to perform (e.g. 'hover', 'definition', 'references', 'diagnostics')"
                },
                "params": {
                    "type": "object",
                    "description": "Parameters for the LSP action"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
        {
            bail!("action is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        _input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        Ok(ToolResult::Error(
            "LSP not configured. No language server is currently running.".to_string(),
        ))
    }
}
