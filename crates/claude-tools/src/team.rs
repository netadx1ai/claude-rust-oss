//! Team tools — SendMessage, ReadMessages, TeamCreate, TeamDelete.
//!
//! Uses SubagentManager for in-memory message passing between agents.
//!
//! **Limitation**: Messages are local to the current process. Cross-machine or
//! cross-session team sync (as used by remote Claude Code teams) requires a
//! shared relay such as an A2A server or persistent message broker. Wire the
//! `claude_core::relay` module into `SubagentManager` to enable remote delivery.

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
            let messages = subagent_mgr.read_messages(&recipient, clear).await;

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

// ---------------------------------------------------------------------------
// TeamCreate
// ---------------------------------------------------------------------------

pub struct TeamCreateTool;

#[async_trait]
impl Tool for TeamCreateTool {
    fn name(&self) -> &str { "TeamCreate" }

    fn description(&self) -> &str {
        "Create a new named team with a config file and shared task list directory"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Create a new team under ~/.claude/teams/<team_name>/.\n\
         Writes a config.json with name, description, created_at, and initial members.\n\
         Also creates ~/.claude/tasks/<team_name>/ for the shared task list.\n\
         Returns an error if the team already exists."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["team_name"],
            "properties": {
                "team_name": {
                    "type": "string",
                    "description": "Identifier for the team"
                },
                "description": {
                    "type": "string",
                    "description": "What this team is working on (optional)"
                }
            }
        })
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input.get("team_name").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            anyhow::bail!("team_name is required");
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, _ctx: &mut ToolContext) -> Result<ToolResult> {
        let team_name = input["team_name"].as_str().unwrap_or("").trim().to_string();
        let description = input
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let team_path = claude_config::dirs::team_dir(&team_name);
        let config_path = claude_config::dirs::team_config_file(&team_name);
        let task_list_path = claude_config::dirs::claude_dir()
            .join("tasks")
            .join(&team_name);

        // Error if team already exists.
        if team_path.exists() {
            return Ok(ToolResult::Error(format!(
                "Team '{}' already exists",
                team_name
            )));
        }

        // Create team directory.
        std::fs::create_dir_all(&team_path).map_err(|e| {
            anyhow::anyhow!("Failed to create team directory {}: {}", team_path.display(), e)
        })?;

        // Write config.json.
        let created_at = Utc::now().to_rfc3339();
        let config = serde_json::json!({
            "team_name": team_name,
            "description": description,
            "created_at": created_at,
            "members": ["team-lead"]
        });
        std::fs::write(&config_path, serde_json::to_string_pretty(&config)?).map_err(|e| {
            anyhow::anyhow!("Failed to write config file {}: {}", config_path.display(), e)
        })?;

        // Create shared task list directory.
        std::fs::create_dir_all(&task_list_path).map_err(|e| {
            anyhow::anyhow!(
                "Failed to create task list directory {}: {}",
                task_list_path.display(),
                e
            )
        })?;

        let result = serde_json::json!({
            "team_name": team_name,
            "config_path": config_path.to_string_lossy(),
            "task_list_path": task_list_path.to_string_lossy(),
            "status": "created"
        });

        Ok(ToolResult::Text(serde_json::to_string_pretty(&result)?))
    }
}

// ---------------------------------------------------------------------------
// TeamDelete
// ---------------------------------------------------------------------------

pub struct TeamDeleteTool;

#[async_trait]
impl Tool for TeamDeleteTool {
    fn name(&self) -> &str { "TeamDelete" }

    fn description(&self) -> &str {
        "Delete a team and its associated directories"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Delete a team by removing ~/.claude/teams/<team_name>/ recursively.\n\
         Also removes ~/.claude/tasks/<team_name>/ (best-effort).\n\
         Returns an error if the team has active members beyond 'team-lead' —\n\
         send shutdown_request to all teammates first."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["team_name"],
            "properties": {
                "team_name": {
                    "type": "string",
                    "description": "Identifier for the team to delete"
                }
            }
        })
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input.get("team_name").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            anyhow::bail!("team_name is required");
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, _ctx: &mut ToolContext) -> Result<ToolResult> {
        let team_name = input["team_name"].as_str().unwrap_or("").trim().to_string();

        let team_path = claude_config::dirs::team_dir(&team_name);
        let config_path = claude_config::dirs::team_config_file(&team_name);
        let task_list_path = claude_config::dirs::claude_dir()
            .join("tasks")
            .join(&team_name);

        // Read config.json to check members.
        if config_path.exists() {
            let raw = std::fs::read_to_string(&config_path).map_err(|e| {
                anyhow::anyhow!("Failed to read config file {}: {}", config_path.display(), e)
            })?;
            let config: serde_json::Value = serde_json::from_str(&raw).map_err(|e| {
                anyhow::anyhow!("Failed to parse config file {}: {}", config_path.display(), e)
            })?;

            if let Some(members) = config.get("members").and_then(|v| v.as_array()) {
                let non_lead: Vec<_> = members
                    .iter()
                    .filter_map(|m| m.as_str())
                    .filter(|&m| m != "team-lead")
                    .collect();
                if !non_lead.is_empty() {
                    return Ok(ToolResult::Error(
                        "Team has active members — send shutdown_request to all teammates first"
                            .to_string(),
                    ));
                }
            }
        }

        // Remove team directory recursively.
        if team_path.exists() {
            std::fs::remove_dir_all(&team_path).map_err(|e| {
                anyhow::anyhow!(
                    "Failed to remove team directory {}: {}",
                    team_path.display(),
                    e
                )
            })?;
        }

        // Remove task list directory (best-effort).
        if task_list_path.exists() {
            let _ = std::fs::remove_dir_all(&task_list_path);
        }

        let result = serde_json::json!({
            "team_name": team_name,
            "status": "deleted"
        });

        Ok(ToolResult::Text(serde_json::to_string_pretty(&result)?))
    }
}
