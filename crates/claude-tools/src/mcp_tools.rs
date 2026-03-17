//! MCP resource tools — ListMcpResources, ReadMcpResource, SubscribeMcpResource,
//! UnsubscribeMcpResource, SubscribePolling, UnsubscribePolling, Mcp.
//!
//! These tools return JSON envelopes that the host process intercepts and
//! routes to the appropriate MCP server connection.

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;

// ---------------------------------------------------------------------------
// ListMcpResources
// ---------------------------------------------------------------------------

pub struct ListMcpResourcesTool;

#[async_trait]
impl Tool for ListMcpResourcesTool {
    fn name(&self) -> &str {
        "ListMcpResources"
    }

    fn description(&self) -> &str {
        "Lists resources from MCP servers"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "List resources exposed by MCP servers.\n\
         Optionally filter by a specific server name."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "server": {
                    "type": "string",
                    "description": "Optional MCP server name to filter by"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, _input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server = input.get("server").and_then(|v| v.as_str()).map(String::from);

        let request = serde_json::json!({
            "type": "mcp_list_resources",
            "server": server,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}

// ---------------------------------------------------------------------------
// ReadMcpResource
// ---------------------------------------------------------------------------

pub struct ReadMcpResourceTool;

#[async_trait]
impl Tool for ReadMcpResourceTool {
    fn name(&self) -> &str {
        "ReadMcpResource"
    }

    fn description(&self) -> &str {
        "Reads a resource from an MCP server"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Read the contents of a resource from a specific MCP server.\n\
         Requires the server name and resource URI."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["server", "uri"],
            "properties": {
                "server": {
                    "type": "string",
                    "description": "The MCP server name"
                },
                "uri": {
                    "type": "string",
                    "description": "The resource URI to read"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input.get("server").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            bail!("server is required");
        }
        if input.get("uri").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            bail!("uri is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server = input["server"].as_str().unwrap_or("").to_string();
        let uri = input["uri"].as_str().unwrap_or("").to_string();

        let request = serde_json::json!({
            "type": "mcp_read_resource",
            "server": server,
            "uri": uri,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}

// ---------------------------------------------------------------------------
// SubscribeMcpResource
// ---------------------------------------------------------------------------

pub struct SubscribeMcpResourceTool;

#[async_trait]
impl Tool for SubscribeMcpResourceTool {
    fn name(&self) -> &str {
        "SubscribeMcpResource"
    }

    fn description(&self) -> &str {
        "Subscribe to resource changes on an MCP server"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Subscribe to change notifications for a resource on an MCP server.\n\
         You will be notified when the resource changes."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["server", "uri"],
            "properties": {
                "server": {
                    "type": "string",
                    "description": "The MCP server name"
                },
                "uri": {
                    "type": "string",
                    "description": "The resource URI to subscribe to"
                },
                "reason": {
                    "type": "string",
                    "description": "Optional reason for the subscription"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input.get("server").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            bail!("server is required");
        }
        if input.get("uri").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            bail!("uri is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server = input["server"].as_str().unwrap_or("").to_string();
        let uri = input["uri"].as_str().unwrap_or("").to_string();
        let reason = input.get("reason").and_then(|v| v.as_str()).map(String::from);

        let request = serde_json::json!({
            "type": "mcp_subscribe_resource",
            "server": server,
            "uri": uri,
            "reason": reason,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}

// ---------------------------------------------------------------------------
// UnsubscribeMcpResource
// ---------------------------------------------------------------------------

pub struct UnsubscribeMcpResourceTool;

#[async_trait]
impl Tool for UnsubscribeMcpResourceTool {
    fn name(&self) -> &str {
        "UnsubscribeMcpResource"
    }

    fn description(&self) -> &str {
        "Unsubscribe from resource changes on an MCP server"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Unsubscribe from change notifications for a resource.\n\
         Can target by server+URI or subscription ID."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "server": {
                    "type": "string",
                    "description": "The MCP server name"
                },
                "uri": {
                    "type": "string",
                    "description": "The resource URI to unsubscribe from"
                },
                "subscriptionId": {
                    "type": "string",
                    "description": "The subscription ID to cancel"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let has_sub_id = input.get("subscriptionId").and_then(|v| v.as_str()).is_some();
        let has_server = input.get("server").and_then(|v| v.as_str()).is_some();
        let has_uri = input.get("uri").and_then(|v| v.as_str()).is_some();
        if !has_sub_id && !(has_server || has_uri) {
            bail!("either subscriptionId or server/uri must be provided");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let request = serde_json::json!({
            "type": "mcp_unsubscribe_resource",
            "server": input.get("server").and_then(|v| v.as_str()),
            "uri": input.get("uri").and_then(|v| v.as_str()),
            "subscriptionId": input.get("subscriptionId").and_then(|v| v.as_str()),
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}

// ---------------------------------------------------------------------------
// SubscribePolling
// ---------------------------------------------------------------------------

pub struct SubscribePollingTool;

#[async_trait]
impl Tool for SubscribePollingTool {
    fn name(&self) -> &str {
        "SubscribePolling"
    }

    fn description(&self) -> &str {
        "Start polling an MCP tool or resource at a specified interval"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Start polling a tool or resource on an MCP server at a regular interval.\n\
         Specify the type (tool or resource), server, and interval in milliseconds."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["type", "server", "intervalMs"],
            "properties": {
                "type": {
                    "type": "string",
                    "enum": ["tool", "resource"],
                    "description": "Whether to poll a tool or resource"
                },
                "server": {
                    "type": "string",
                    "description": "The MCP server name"
                },
                "toolName": {
                    "type": "string",
                    "description": "The tool name to poll (when type is 'tool')"
                },
                "arguments": {
                    "type": "object",
                    "description": "Arguments to pass to the tool (when type is 'tool')"
                },
                "uri": {
                    "type": "string",
                    "description": "The resource URI to poll (when type is 'resource')"
                },
                "intervalMs": {
                    "type": "number",
                    "description": "Polling interval in milliseconds"
                },
                "reason": {
                    "type": "string",
                    "description": "Optional reason for polling"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let poll_type = input.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if !["tool", "resource"].contains(&poll_type) {
            bail!("type must be 'tool' or 'resource'");
        }
        if input.get("server").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            bail!("server is required");
        }
        if input.get("intervalMs").and_then(|v| v.as_f64()).is_none() {
            bail!("intervalMs is required and must be a number");
        }
        if poll_type == "tool"
            && input
                .get("toolName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .is_empty()
        {
            bail!("toolName is required when type is 'tool'");
        }
        if poll_type == "resource"
            && input
                .get("uri")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .is_empty()
        {
            bail!("uri is required when type is 'resource'");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let request = serde_json::json!({
            "type": "mcp_subscribe_polling",
            "pollType": input.get("type").and_then(|v| v.as_str()),
            "server": input.get("server").and_then(|v| v.as_str()),
            "toolName": input.get("toolName").and_then(|v| v.as_str()),
            "arguments": input.get("arguments"),
            "uri": input.get("uri").and_then(|v| v.as_str()),
            "intervalMs": input.get("intervalMs").and_then(|v| v.as_f64()),
            "reason": input.get("reason").and_then(|v| v.as_str()),
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}

// ---------------------------------------------------------------------------
// UnsubscribePolling
// ---------------------------------------------------------------------------

pub struct UnsubscribePollingTool;

#[async_trait]
impl Tool for UnsubscribePollingTool {
    fn name(&self) -> &str {
        "UnsubscribePolling"
    }

    fn description(&self) -> &str {
        "Stop polling an MCP tool or resource"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Stop a previously started polling subscription.\n\
         Can target by subscription ID, or by server and target name."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "subscriptionId": {
                    "type": "string",
                    "description": "The subscription ID to cancel"
                },
                "server": {
                    "type": "string",
                    "description": "The MCP server name"
                },
                "target": {
                    "type": "string",
                    "description": "The tool name or resource URI to stop polling"
                }
            }
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let has_sub_id = input
            .get("subscriptionId")
            .and_then(|v| v.as_str())
            .is_some();
        let has_server = input.get("server").and_then(|v| v.as_str()).is_some();
        let has_target = input.get("target").and_then(|v| v.as_str()).is_some();
        if !has_sub_id && !(has_server || has_target) {
            bail!("either subscriptionId or server/target must be provided");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let request = serde_json::json!({
            "type": "mcp_unsubscribe_polling",
            "subscriptionId": input.get("subscriptionId").and_then(|v| v.as_str()),
            "server": input.get("server").and_then(|v| v.as_str()),
            "target": input.get("target").and_then(|v| v.as_str()),
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}

// ---------------------------------------------------------------------------
// Mcp (generic passthrough)
// ---------------------------------------------------------------------------

pub struct McpTool;

#[async_trait]
impl Tool for McpTool {
    fn name(&self) -> &str {
        "Mcp"
    }

    fn description(&self) -> &str {
        "Generic MCP tool call passthrough"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Execute a generic MCP tool call. The input is passed through as-is\n\
         to the MCP server for processing."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "additionalProperties": true
        })
    }

    fn should_defer(&self) -> bool {
        true
    }

    async fn validate_input(&self, _input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let request = serde_json::json!({
            "type": "mcp_tool_call",
            "input": input,
        });

        Ok(ToolResult::Text(
            serde_json::to_string(&request).unwrap_or_default(),
        ))
    }
}
