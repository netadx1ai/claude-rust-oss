//! Interaction tools — AskUserQuestion, ExitPlanMode, Config.
//!
//! Features:
//! - AskUserQuestionTool: structured question/option input
//! - ExitPlanModeTool: plan mode exit with allowed prompts
//! - ConfigTool: read/write configuration values

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;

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

        // Fallback: return JSON request for hosts that don't support the channel.
        let request = serde_json::json!({
            "type": "user_question",
            "question": question,
            "options": options,
        });
        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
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
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let mode = input
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("default")
            .to_string();
        let allowed_prompts = input
            .get("allowed_prompts")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str())
                    .map(String::from)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        let request = serde_json::json!({
            "type": "exit_plan_mode",
            "mode": mode,
            "allowed_prompts": allowed_prompts,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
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
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let action = input["action"].as_str().unwrap_or("read").to_string();
        let key = input
            .get("key")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let value = input.get("value").and_then(|v| v.as_str()).map(String::from);

        let request = serde_json::json!({
            "type": "config_request",
            "action": action,
            "key": key,
            "value": value,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }

}
