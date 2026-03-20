//! Team tools — SendMessage and ReadMessages.
//!
//! Uses SubagentManager for in-memory message passing between agents.

use anyhow::Result;
use async_trait::async_trait;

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
         Messages are queued in the SubagentManager and can be \n\
         read by the recipient using ReadMessages.\n\
         \n\
         Addressing:\n\
         - Use a specific agent name (e.g., 'researcher') to send to that agent\n\
         - Use '*' to broadcast to all teammates (except yourself)\n\
         \n\
         Structured message protocols:\n\
         - shutdown_request: asks teammate to gracefully shut down\n\
         - shutdown_approval: teammate accepts shutdown\n\
         - plan_approval / plan_rejection: for plan-mode teammates"
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["to", "message"],
            "properties": {
                "to": {
                    "type": "string",
                    "description": "The agent name or session ID to send the message to. Use '*' for broadcast."
                },
                "message": {
                    "type": "string",
                    "description": "The message content"
                },
                "summary": {
                    "type": "string",
                    "description": "Optional short summary of the message (5-10 words)"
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

        // Handle broadcast to all teammates
        if to == "*" {
            // Broadcast to all agents in the same team
            if let Some(ref _team_name) = ctx.team_name {
                // TODO: Get all teammate names and send to each
                // For now, just send to the message queue
            }
        }

        // Send message via SubagentManager
        if let Some(ref subagent_mgr) = ctx.subagent_manager {
            let from = ctx.session_id.clone();
            subagent_mgr.send_message(&from, &to, &message, summary.as_deref()).await?;
            
            Ok(ToolResult::Text(format!(
                "Message queued for '{}'",
                to
            )))
        } else {
            // Fallback: no subagent manager available
            Ok(ToolResult::Text(format!(
                "Message queued for '{}' (no subagent manager available)",
                to
            )))
        }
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
         Messages are stored in the SubagentManager.\n\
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

        // Read messages via SubagentManager
        if let Some(ref subagent_mgr) = ctx.subagent_manager {
            let messages = subagent_mgr.read_messages(&recipient, clear).await?;

            if messages.is_empty() {
                return Ok(ToolResult::Text("No pending messages.".to_string()));
            }

            let formatted = messages
                .iter()
                .map(|m| {
                    let from = &m.from;
                    let ts = m.timestamp.format("%Y-%m-%d %H:%M:%S UTC");
                    let msg = &m.message;
                    let summary = m.summary.as_deref().unwrap_or("");
                    let summary_display = if !summary.is_empty() {
                        format!(" [{}] ", summary)
                    } else {
                        String::new()
                    };
                    format!("[{ts}] from={from}{summary_display}\n{msg}")
                })
                .collect::<Vec<_>>()
                .join("\n\n---\n\n");

            Ok(ToolResult::Text(format!(
                "{} message(s):\n\n{}",
                messages.len(),
                formatted
            )))
        } else {
            Ok(ToolResult::Text("No pending messages (no subagent manager available).".to_string()))
        }
    }
}
