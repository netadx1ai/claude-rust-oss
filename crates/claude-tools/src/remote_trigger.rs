//! RemoteTrigger tool — CRUD for scheduled remote Claude Code agents via CCR API.
//!
//! Thin HTTP client: construct URL + headers + body, return raw response.
//! Auth uses claude.ai OAuth token in-process (token never reaches shell).

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use serde_json::Value;

/// Beta header for CCR triggers API.
const CCR_TRIGGERS_BETA: &str = "ccr-triggers-2026-01-30";

pub struct RemoteTriggerTool;

#[async_trait]
impl Tool for RemoteTriggerTool {
    fn name(&self) -> &str {
        "RemoteTrigger"
    }

    fn description(&self) -> &str {
        "Manage scheduled remote Claude Code agents (triggers) via the claude.ai CCR API. \
         Auth is handled in-process -- the token never reaches the shell."
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Create, list, get, update, or run scheduled remote Claude Code agents (triggers). \
         Each trigger is a cron-scheduled job that spawns a fully isolated remote session.\n\n\
         Actions:\n\
         - list: List all triggers\n\
         - get: Get a trigger by ID\n\
         - create: Create a new trigger (requires body)\n\
         - update: Update a trigger (requires trigger_id and body)\n\
         - run: Manually run a trigger (requires trigger_id)"
            .to_string()
    }

    fn input_schema(&self) -> Value {
        serde_json::json!({
            "type": "object",
            "required": ["action"],
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["list", "get", "create", "update", "run"],
                    "description": "The CRUD+run action to perform"
                },
                "trigger_id": {
                    "type": "string",
                    "pattern": "^[\\w-]+$",
                    "description": "Required for get, update, and run"
                },
                "body": {
                    "type": "object",
                    "description": "JSON body for create and update"
                }
            }
        })
    }

    fn is_read_only(&self, input: &Value) -> bool {
        matches!(
            input.get("action").and_then(|v| v.as_str()),
            Some("list" | "get")
        )
    }

    fn should_defer(&self) -> bool {
        true
    }

    fn is_concurrency_safe(&self, _input: &Value) -> bool {
        true
    }

    async fn validate_input(&self, input: &Value, _ctx: &ToolContext) -> Result<()> {
        let action = input
            .get("action")
            .and_then(|v| v.as_str())
            .unwrap_or("");

        match action {
            "list" => {}
            "get" | "run" => {
                if input
                    .get("trigger_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .is_empty()
                {
                    bail!("trigger_id is required for {action}");
                }
            }
            "create" => {
                if input.get("body").is_none() {
                    bail!("body is required for create");
                }
            }
            "update" => {
                if input
                    .get("trigger_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .is_empty()
                {
                    bail!("trigger_id is required for update");
                }
                if input.get("body").is_none() {
                    bail!("body is required for update");
                }
            }
            _ => bail!("invalid action: {action}"),
        }

        Ok(())
    }

    async fn execute(&self, input: Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let action = input["action"].as_str().unwrap_or("");
        let trigger_id = input.get("trigger_id").and_then(|v| v.as_str());
        let body = input.get("body");

        // Get OAuth token from context.
        let token = ctx
            .oauth_access_token
            .as_deref()
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Not authenticated with a claude.ai account. Run /login and try again."
                )
            })?
            .to_string();

        // Get org UUID from context.
        let org_uuid = ctx.org_uuid.as_deref().ok_or_else(|| {
            anyhow::anyhow!("Unable to resolve organization UUID.")
        })?;

        // Build base URL.
        let base_url = ctx
            .api_base_url
            .as_deref()
            .unwrap_or("https://api.claude.ai");
        let triggers_url = format!("{base_url}/v1/code/triggers");

        // Build endpoint and method.
        let (method, url) = match action {
            "list" => ("GET", triggers_url),
            "get" => ("GET", format!("{triggers_url}/{}", trigger_id.unwrap())),
            "create" => ("POST", triggers_url),
            "update" => ("POST", format!("{triggers_url}/{}", trigger_id.unwrap())),
            "run" => (
                "POST",
                format!("{triggers_url}/{}/run", trigger_id.unwrap()),
            ),
            _ => unreachable!("validated above"),
        };

        // Build request.
        let client = reqwest::Client::new();
        let mut req = match method {
            "GET" => client.get(&url),
            "POST" => client.post(&url),
            _ => unreachable!(),
        };

        req = req
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/json")
            .header("anthropic-version", "2023-06-01")
            .header("anthropic-beta", CCR_TRIGGERS_BETA)
            .header("x-organization-uuid", org_uuid);

        if let Some(body) = body {
            req = req.json(body);
        }

        // Send request -- accept all status codes (no error on 4xx/5xx).
        let resp = req.send().await?;
        let status = resp.status().as_u16();
        let body_text = resp.text().await.unwrap_or_default();

        // Pretty-print JSON if possible.
        let json_str = if let Ok(parsed) = serde_json::from_str::<Value>(&body_text) {
            serde_json::to_string_pretty(&parsed).unwrap_or(body_text)
        } else {
            body_text
        };

        Ok(ToolResult::Text(format!("HTTP {status}\n{json_str}")))
    }
}
