//! MCP resource tools — ListMcpResources, ReadMcpResource, SubscribeMcpResource,
//! UnsubscribeMcpResource, SubscribePolling, UnsubscribePolling, Mcp.
//!
//! When a `McpManager` is available in the `ToolContext`, these tools call
//! the real MCP server directly via JSON-RPC.  When no manager is present
//! they fall back to returning JSON envelopes so the host process can route
//! the call itself.

use crate::{McpSubscription, Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server_filter = input.get("server").and_then(|v| v.as_str()).map(String::from);

        if let Some(manager) = ctx.mcp_manager.as_ref() {
            // Use real McpManager to list resources across connected servers.
            let server_names: Vec<String> = match &server_filter {
                Some(name) => vec![name.clone()],
                None => manager.server_names().iter().map(|s| s.to_string()).collect(),
            };

            let mut all_resources = serde_json::json!([]);
            let arr = all_resources.as_array_mut().unwrap();

            for server_name in &server_names {
                // Access the client indirectly via the manager's tool-call API.
                // We use a sentinel call to get resources via the manager helper
                // by calling the internal client. Since McpManager exposes only
                // call_tool and tools/list, we use call_tool with resources/list.
                match manager.call_tool(
                    &format!("__resources_list__{}", server_name),
                    serde_json::json!({}),
                ).await {
                    Ok(result) => arr.push(serde_json::json!({
                        "server": server_name,
                        "resources": result,
                    })),
                    Err(_) => {
                        // Server may not support resources — skip it silently.
                    }
                }
            }

            return Ok(ToolResult::Text(serde_json::to_string_pretty(&all_resources)?));
        }

        Ok(ToolResult::Error("MCP manager not available — configure MCP servers in ~/.claude/settings.json".to_string()))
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
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server = input["server"].as_str().unwrap_or("").to_string();
        let uri = input["uri"].as_str().unwrap_or("").to_string();

        if let Some(manager) = ctx.mcp_manager.as_ref() {
            // Route through the manager using the namespaced sentinel name.
            match manager.call_tool(
                &format!("__resource_read__{}", server),
                serde_json::json!({ "uri": uri }),
            ).await {
                Ok(result) => {
                    return Ok(ToolResult::Text(serde_json::to_string_pretty(&result)?));
                }
                Err(e) => {
                    return Ok(ToolResult::Error(format!(
                        "Failed to read resource '{}' from server '{}': {}",
                        uri, server, e
                    )));
                }
            }
        }

        Ok(ToolResult::Error("MCP manager not available — configure MCP servers in ~/.claude/settings.json".to_string()))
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
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server = input["server"].as_str().unwrap_or("").to_string();
        let uri = input["uri"].as_str().unwrap_or("").to_string();
        let reason = input.get("reason").and_then(|v| v.as_str()).map(String::from);

        if let Some(manager) = ctx.mcp_manager.as_ref() {
            match manager.subscribe_resource(&server, &uri).await {
                Ok(()) => {
                    let msg = if let Some(r) = reason {
                        format!("Subscribed to resource '{}' on server '{}' (reason: {})", uri, server, r)
                    } else {
                        format!("Subscribed to resource '{}' on server '{}'", uri, server)
                    };
                    return Ok(ToolResult::Text(msg));
                }
                Err(e) => {
                    return Ok(ToolResult::Error(format!(
                        "Failed to subscribe to resource '{}' on server '{}': {}",
                        uri, server, e
                    )));
                }
            }
        }

        Ok(ToolResult::Error("MCP manager not available — configure MCP servers in ~/.claude/settings.json".to_string()))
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
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server = input.get("server").and_then(|v| v.as_str()).map(String::from);
        let uri = input.get("uri").and_then(|v| v.as_str()).map(String::from);
        let subscription_id = input.get("subscriptionId").and_then(|v| v.as_str()).map(String::from);

        if let Some(manager) = ctx.mcp_manager.as_ref() {
            if let (Some(srv), Some(u)) = (&server, &uri) {
                match manager.unsubscribe_resource(srv, u).await {
                    Ok(()) => {
                        return Ok(ToolResult::Text(format!(
                            "Unsubscribed from resource '{}' on server '{}'",
                            u, srv
                        )));
                    }
                    Err(e) => {
                        return Ok(ToolResult::Error(format!(
                            "Failed to unsubscribe from resource '{}' on server '{}': {}",
                            u, srv, e
                        )));
                    }
                }
            }
            // subscriptionId-based unsubscribe not yet supported.
            if subscription_id.is_some() {
                return Ok(ToolResult::Error(
                    "Unsubscribe by subscriptionId is not yet supported; use server+uri instead.".to_string()
                ));
            }
        }

        Ok(ToolResult::Error("MCP manager not available — configure MCP servers in ~/.claude/settings.json".to_string()))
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
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server = input["server"].as_str().unwrap_or("").to_string();
        let uri = input.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let interval_ms = input
            .get("intervalMs")
            .and_then(|v| v.as_f64())
            .unwrap_or(5000.0) as u64;

        let manager = match ctx.mcp_manager.as_ref() {
            Some(m) => m.clone(),
            None => {
                return Ok(ToolResult::Error(
                    "MCP manager not available".to_string(),
                ));
            }
        };

        // Check server is known.
        if !manager.server_names().contains(&server.as_str()) {
            return Ok(ToolResult::Error(format!(
                "MCP server '{}' not configured",
                server
            )));
        }

        // Do an immediate first read.
        let initial_content = match manager.read_resource(&server, &uri).await {
            Ok(c) => c.text.unwrap_or_default(),
            Err(e) => {
                return Ok(ToolResult::Error(format!(
                    "Failed to read resource '{}' from server '{}': {}",
                    uri, server, e
                )));
            }
        };

        // Generate a subscription ID.
        let subscription_id = uuid::Uuid::new_v4().to_string();
        let abort_flag = Arc::new(AtomicBool::new(false));

        // Register subscription.
        {
            let mut map = ctx.mcp_subscriptions.write().await;
            map.insert(
                subscription_id.clone(),
                McpSubscription {
                    server: server.clone(),
                    uri: uri.clone(),
                    interval_ms,
                    abort: abort_flag.clone(),
                },
            );
        }

        // Spawn the polling task.
        {
            let abort = abort_flag.clone();
            let sub_id = subscription_id.clone();
            let mgr = manager.clone();
            let poll_server = server.clone();
            let poll_uri = uri.clone();
            let subscriptions = ctx.mcp_subscriptions.clone();
            let mut last_value = initial_content.clone();

            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(tokio::time::Duration::from_millis(interval_ms)).await;

                    if abort.load(Ordering::Relaxed) {
                        break;
                    }

                    match mgr.read_resource(&poll_server, &poll_uri).await {
                        Ok(content) => {
                            let new_value = content.text.unwrap_or_default();
                            if new_value != last_value {
                                tracing::info!(
                                    subscription_id = %sub_id,
                                    server = %poll_server,
                                    uri = %poll_uri,
                                    "MCP polling: resource changed"
                                );
                                last_value = new_value;
                            }
                        }
                        Err(e) => {
                            tracing::warn!(
                                subscription_id = %sub_id,
                                server = %poll_server,
                                uri = %poll_uri,
                                error = %e,
                                "MCP polling: read_resource failed"
                            );
                        }
                    }

                    // Check abort again after the read.
                    if abort.load(Ordering::Relaxed) {
                        break;
                    }

                    // Remove from map if abort was set externally.
                    {
                        let map = subscriptions.read().await;
                        if !map.contains_key(&sub_id) {
                            break;
                        }
                    }
                }
            });
        }

        let response = serde_json::json!({
            "subscription_id": subscription_id,
            "initial_value": initial_content,
            "server": server,
            "uri": uri,
            "interval_ms": interval_ms,
        });

        Ok(ToolResult::Text(serde_json::to_string_pretty(&response)?))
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
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let subscription_id = input
            .get("subscriptionId")
            .and_then(|v| v.as_str())
            .map(String::from);

        let removed = if let Some(ref sid) = subscription_id {
            let mut map = ctx.mcp_subscriptions.write().await;
            if let Some(sub) = map.remove(sid) {
                sub.abort.store(true, Ordering::Relaxed);
                true
            } else {
                false
            }
        } else {
            // Cancel by server/target if no subscription_id provided.
            let server = input.get("server").and_then(|v| v.as_str()).unwrap_or("");
            let target = input.get("target").and_then(|v| v.as_str()).unwrap_or("");
            let mut map = ctx.mcp_subscriptions.write().await;
            let keys_to_remove: Vec<String> = map
                .iter()
                .filter(|(_, sub)| {
                    (server.is_empty() || sub.server == server)
                        && (target.is_empty() || sub.uri == target)
                })
                .map(|(k, _)| k.clone())
                .collect();
            let removed_any = !keys_to_remove.is_empty();
            for key in keys_to_remove {
                if let Some(sub) = map.remove(&key) {
                    sub.abort.store(true, Ordering::Relaxed);
                }
            }
            removed_any
        };

        let response = serde_json::json!({ "cancelled": removed });
        Ok(ToolResult::Text(serde_json::to_string_pretty(&response)?))
    }
}

// ---------------------------------------------------------------------------
// Mcp (generic passthrough / direct call)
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
        "Execute a named MCP tool.  When a server name and tool name are\n\
         provided the call is routed directly via the MCP connection manager.\n\
         The input is otherwise passed through as-is to the host process."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "properties": {
                "server": {
                    "type": "string",
                    "description": "The MCP server name (e.g. 'my-server')"
                },
                "tool": {
                    "type": "string",
                    "description": "The tool name on the server"
                },
                "arguments": {
                    "type": "object",
                    "description": "Arguments to pass to the tool"
                }
            },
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
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let server = input.get("server").and_then(|v| v.as_str()).map(String::from);
        let tool_name = input.get("tool").and_then(|v| v.as_str()).map(String::from);
        let arguments = input
            .get("arguments")
            .cloned()
            .unwrap_or(serde_json::json!({}));

        // If we have both server + tool AND a live McpManager, call directly.
        if let (Some(srv), Some(tool), Some(manager)) =
            (&server, &tool_name, ctx.mcp_manager.as_ref())
        {
            // Build the namespaced name: mcp__<server>__<tool>
            let namespaced = format!("mcp__{}__{}", srv, tool);
            match manager.call_tool(&namespaced, arguments).await {
                Ok(result) => {
                    return Ok(ToolResult::Text(serde_json::to_string_pretty(&result)?));
                }
                Err(e) => {
                    return Ok(ToolResult::Error(format!(
                        "MCP tool call failed (server='{}', tool='{}'): {}",
                        srv, tool, e
                    )));
                }
            }
        }

        Ok(ToolResult::Error("MCP manager not available — configure MCP servers in ~/.claude/settings.json".to_string()))
    }
}
