//! Team tools — SendMessage and ReadMessages.
//!
//! Uses file-based IPC: messages are written to / read from
//! `~/.claude/messages/{recipient}.jsonl`.

use std::io::Write as IoWrite;

use anyhow::Result;
use async_trait::async_trait;
use chrono::Utc;

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};

// ---------------------------------------------------------------------------
// SendMessage
// ---------------------------------------------------------------------------

pub struct SendMessageTool;

#[async_trait]
impl Tool for SendMessageTool {
    fn name(&self) -> &str { "SendMessage" }

    fn description(&self) -> &str {
        "Send a message to a teammate agent via the shared message queue"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Send a message to a teammate agent.\n\
         Messages are queued in ~/.claude/messages/{to}.jsonl and can be \
         read by the recipient using ReadMessages."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["to", "message"],
            "properties": {
                "to": {
                    "type": "string",
                    "description": "The agent name or session ID to send the message to"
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

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input.get("to").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            anyhow::bail!("to is required");
        }
        if input.get("message").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            anyhow::bail!("message is required");
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let to = input["to"].as_str().unwrap_or("").trim().to_string();
        let message = input["message"].as_str().unwrap_or("").to_string();
        let summary = input.get("summary").and_then(|v| v.as_str()).map(String::from);

        let messages_dir = claude_config::dirs::claude_dir().join("messages");
        std::fs::create_dir_all(&messages_dir)?;

        // Sanitise recipient name to a safe filename (replace path separators).
        let safe_to = to.replace(['/', '\\', ':'], "_");
        let queue_file = messages_dir.join(format!("{safe_to}.jsonl"));

        let entry = serde_json::json!({
            "from": ctx.session_id,
            "to": to,
            "message": message,
            "summary": summary,
            "timestamp": Utc::now().to_rfc3339(),
        });

        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&queue_file)?;
        writeln!(f, "{}", serde_json::to_string(&entry)?)?;

        Ok(ToolResult::Text(format!(
            "Message queued for '{}'. Queue: {}",
            to,
            queue_file.display()
        )))
    }
}

// ---------------------------------------------------------------------------
// ReadMessages
// ---------------------------------------------------------------------------

pub struct ReadMessagesTool;

#[async_trait]
impl Tool for ReadMessagesTool {
    fn name(&self) -> &str { "ReadMessages" }

    fn description(&self) -> &str {
        "Read (and optionally clear) pending messages sent to this agent"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Read pending messages sent to this agent session.\n\
         Messages are stored in ~/.claude/messages/{session_id}.jsonl.\n\
         Pass clear=false to keep the messages after reading (default: clear)."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "recipient": {
                    "type": "string",
                    "description": "Agent name or session ID to read messages for. Defaults to current session ID."
                },
                "clear": {
                    "type": "boolean",
                    "description": "Clear the queue after reading (default: true)"
                }
            }
        })
    }

    fn should_defer(&self) -> bool { true }
    fn is_read_only(&self, _input: &serde_json::Value) -> bool { false }

    async fn validate_input(&self, _input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let recipient = input
            .get("recipient")
            .and_then(|v| v.as_str())
            .unwrap_or(&ctx.session_id)
            .to_string();
        let clear = input.get("clear").and_then(|v| v.as_bool()).unwrap_or(true);

        let safe_name = recipient.replace(['/', '\\', ':'], "_");
        let queue_file = claude_config::dirs::claude_dir()
            .join("messages")
            .join(format!("{safe_name}.jsonl"));

        if !queue_file.exists() {
            return Ok(ToolResult::Text("No pending messages.".to_string()));
        }

        let content = std::fs::read_to_string(&queue_file)?;
        if content.trim().is_empty() {
            return Ok(ToolResult::Text("No pending messages.".to_string()));
        }

        let messages: Vec<serde_json::Value> = content
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();

        if clear {
            // Truncate the file.
            std::fs::write(&queue_file, "")?;
        }

        let formatted = messages
            .iter()
            .map(|m| {
                let from = m["from"].as_str().unwrap_or("?");
                let ts = m["timestamp"].as_str().unwrap_or("?");
                let msg = m["message"].as_str().unwrap_or("?");
                format!("[{ts}] from={from}\n{msg}")
            })
            .collect::<Vec<_>>()
            .join("\n\n---\n\n");

        Ok(ToolResult::Text(format!(
            "{} message(s):\n\n{formatted}",
            messages.len()
        )))
    }
}
