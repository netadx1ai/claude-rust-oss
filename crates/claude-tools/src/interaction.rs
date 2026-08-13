//! Interaction tools — AskUserQuestion, ExitPlanMode, Config.
//!
//! Features:
//! - AskUserQuestionTool: structured question/option input
//! - ExitPlanModeTool: plan mode exit with allowed prompts
//! - ConfigTool: read/write configuration values

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use claude_config::SettingsManager;
use claude_permissions::PermissionMode;
// ---------------------------------------------------------------------------
// AskUserQuestionTool
// ---------------------------------------------------------------------------

pub struct AskUserQuestionTool;

#[async_trait]
impl Tool for AskUserQuestionTool {
    fn name(&self) -> &str {
        "AskUserQuestion"
    }

    fn aliases(&self) -> Vec<&str> {
        vec!["AskUser"]
    }

    fn description(&self) -> &str {
        "Ask the user a question and wait for their response"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        r#"Ask the user a question and wait for their response. Use this ONLY when you genuinely cannot proceed without user input.

When NOT to use this tool:
- Do NOT ask for confirmation before performing safe, reversible actions (reading files, editing code, running tests)
- Do NOT ask which approach to take when there is a clearly best option — just do it
- Do NOT ask clarifying questions that you can resolve by reading the code or documentation
- Do NOT use this to present a plan for approval — just execute the plan

When to use this tool:
- The user's request is genuinely ambiguous and could mean very different things
- You need credentials, API keys, or other secrets the user must provide
- A destructive or hard-to-reverse action needs explicit confirmation
- The user explicitly asked you to check with them before proceeding"#
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["question"],
            "properties": {
                "question": {
                    "type": "string",
                    "description": "The question to ask the user"
                },
                "options": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "label": { "type": "string" },
                            "value": { "type": "string" },
                            "description": { "type": "string" }
                        }
                    },
                    "description": "Optional list of choices"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let question = input
            .get("question")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if question.is_empty() {
            bail!("question is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let question = input["question"].as_str().unwrap_or("").to_string();
        let options = input.get("options").cloned();

        // If we have a user question channel, send the request and wait for the response.
        if let Some(ref tx) = ctx.user_question_tx {
            let (response_tx, response_rx) = tokio::sync::oneshot::channel();
            let request = crate::UserQuestionRequest {
                question: question.clone(),
                options: options.clone(),
                response_tx,
            };
            if tx.send(request).is_ok() {
                // Block until the UI sends back the user's response.
                match response_rx.await {
                    Ok(response) => return Ok(ToolResult::Text(response)),
                    Err(_) => return Ok(ToolResult::Error(
                        "User question was cancelled".to_string(),
                    )),
                }
            }
        }

        // Fallback: read from stdin for non-TUI (CLI) contexts.
        use tokio::io::AsyncBufReadExt;
        let stdout_guard = tokio::io::stdout();
        drop(stdout_guard); // just ensure stdout flushed via print!
        if !question.is_empty() {
            eprintln!("{}", question);
            if let Some(ref opts) = options {
                if let Some(arr) = opts.as_array() {
                    for (i, o) in arr.iter().enumerate() {
                        let label = o.get("label").and_then(|v| v.as_str()).unwrap_or("");
                        eprintln!("  {}) {}", i + 1, label);
                    }
                }
            }
            eprint!("> ");
        }
        let stdin = tokio::io::stdin();
        let mut reader = tokio::io::BufReader::new(stdin);
        let mut line = String::new();
        match reader.read_line(&mut line).await {
            Ok(0) | Err(_) => Ok(ToolResult::Error("No response from stdin".to_string())),
            Ok(_) => Ok(ToolResult::Text(line.trim_end_matches('\n').to_string())),
        }
    }

}

// ---------------------------------------------------------------------------
// ExitPlanModeTool
// ---------------------------------------------------------------------------

pub struct ExitPlanModeTool;

#[async_trait]
impl Tool for ExitPlanModeTool {
    fn name(&self) -> &str {
        "ExitPlanMode"
    }

    fn description(&self) -> &str {
        "Exit plan mode and switch to a different permission mode"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Exit plan mode. Use this when you have a plan and want to start executing.\n\
         You can specify which mode to switch to."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "mode": {
                    "type": "string",
                    "enum": ["default", "auto", "accept-edits", "dont-ask"],
                    "description": "Permission mode to switch to (default: 'default')"
                },
                "allowed_prompts": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Prompts that the agent should be allowed to execute"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(
        &self,
        _input: &serde_json::Value,
        _ctx: &ToolContext,
    ) -> Result<()> {
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let mode_str = input
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("default");

        let new_mode = mode_str
            .parse::<PermissionMode>()
            .unwrap_or(PermissionMode::Default);

        // Write directly to the shared live permission mode so the agent loop
        // immediately enforces the new tier without a host round-trip.
        if let Some(ref lock) = ctx.live_permission_mode {
            if let Ok(mut guard) = lock.lock() {
                *guard = new_mode;
            }
        }

        Ok(ToolResult::Text(format!("Switched to {} mode.", mode_str)))
    }

}

// ---------------------------------------------------------------------------
// ConfigTool
// ---------------------------------------------------------------------------

pub struct ConfigTool;

#[async_trait]
impl Tool for ConfigTool {
    fn name(&self) -> &str {
        "Config"
    }

    fn description(&self) -> &str {
        "Read or write Claude Code configuration"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Read or write Claude Code configuration values.\n\
         Useful for checking or changing settings during a session."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["action"],
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["read", "write"],
                    "description": "Whether to read or write a config value"
                },
                "key": {
                    "type": "string",
                    "description": "The configuration key"
                },
                "value": {
                    "type": "string",
                    "description": "The value to set (for write action)"
                }
            }
        })
    }

    fn is_read_only(&self, input: &serde_json::Value) -> bool {
        input
            .get("action")
            .and_then(|v| v.as_str())
            .map(|a| a == "read")
            .unwrap_or(true)
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let action = input
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !["read", "write"].contains(&action) {
            bail!("action must be 'read' or 'write'");
        }
        if action == "write" && input.get("value").is_none() {
            bail!("value is required for write action");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let action = input["action"].as_str().unwrap_or("read");
        let key = input
            .get("key")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let cwd = ctx.cwd.clone();

        match action {
            "read" => {
                let mgr = SettingsManager::load(&cwd)?;
                if key.is_empty() {
                    let json = serde_json::to_string_pretty(&mgr.merged)?;
                    Ok(ToolResult::Text(json))
                } else {
                    let obj = serde_json::to_value(&mgr.merged)?;
                    let val = obj.get(&key).cloned().unwrap_or(serde_json::Value::Null);
                    Ok(ToolResult::Text(val.to_string()))
                }
            }
            "write" => {
                let raw_value =
                    input.get("value").cloned().unwrap_or(serde_json::Value::Null);
                let user_path = claude_config::claude_dir().join("settings.json");
                let mut user_json = if user_path.exists() {
                    let bytes = std::fs::read(&user_path)?;
                    serde_json::from_slice::<serde_json::Value>(&bytes)?
                } else {
                    serde_json::Value::Object(serde_json::Map::new())
                };
                if let serde_json::Value::Object(ref mut map) = user_json {
                    map.insert(key.clone(), raw_value);
                } else {
                    bail!("user settings file is not a JSON object");
                }
                let pretty = serde_json::to_string_pretty(&user_json)?;
                if let Some(parent) = user_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&user_path, pretty)?;
                Ok(ToolResult::Text(format!("Set {} successfully.", key)))
            }
            other => bail!("unknown config action: {}", other),
        }
    }

}
