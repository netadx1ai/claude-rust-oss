//! Team tools — SendMessage.
//!
//! Returns a JSON envelope for the host to route to the target teammate.

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;

// ---------------------------------------------------------------------------
// SendMessage
// ---------------------------------------------------------------------------

pub struct SendMessageTool;

#[async_trait]
impl Tool for SendMessageTool {
    fn name(&self) -> &str {
        "SendMessage"
    }

    fn description(&self) -> &str {
        "Send a message to a teammate"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Send a message to a teammate agent.\n\
         The host will route the message to the specified recipient."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["to", "message"],
            "properties": {
                "to": {
                    "type": "string",
                    "description": "The teammate to send the message to"
                },
                "message": {
                    "type": "string",
                    "description": "The message content"
                },
                "summary": {
                    "type": "string",
                    "description": "Optional short summary of the message"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input.get("to").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            bail!("to is required");
        }
        if input
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .is_empty()
        {
            bail!("message is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let to = input["to"].as_str().unwrap_or("").to_string();
        let message = input["message"].as_str().unwrap_or("").to_string();
        let summary = input.get("summary").and_then(|v| v.as_str()).map(String::from);

        let request = serde_json::json!({
            "type": "send_message",
            "to": to,
            "message": message,
            "summary": summary,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}
