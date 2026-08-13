//! MCP client for communicating with a single server.

use std::sync::atomic::{AtomicI64, Ordering};
use anyhow::{Context, Result};
use tracing::{debug, info};

use crate::config::McpServerConfig;
use crate::transport::{
    HttpTransport, McpTransport, SdkTransport, SseIdeTransport, SseTransport, StdioTransport,
    WebSocketTransport, WsIdeTransport,
};
use crate::types::{
    JsonRpcRequest, JsonRpcResponse, McpPromptDefinition, McpPromptMessage, McpResource,
    McpResourceContent, McpToolDefinition,
};

/// An MCP client connected to a single server.
pub struct McpClient {
    /// The server's name.
    name: String,
    /// The transport layer.
    transport: Box<dyn McpTransport>,
    /// Monotonically increasing request ID counter.
    next_id: AtomicI64,
    /// Capabilities reported by the server.
    server_capabilities: Option<serde_json::Value>,
}

impl McpClient {
    /// Connect to an MCP server using the given configuration.
    pub async fn connect(name: &str, config: &McpServerConfig) -> Result<Self> {
        let transport: Box<dyn McpTransport> = match config.type_.as_str() {
            "sse" => {
                let url = config
                    .url
                    .as_deref()
                    .context("SSE transport requires a URL")?;
                Box::new(SseTransport::connect(url).await?)
            }
            "http" | "streamable-http" => {
                let url = config
                    .url
                    .as_deref()
                    .context("HTTP transport requires a URL")?;
                Box::new(HttpTransport::new(url))
            }
            "websocket" | "ws" => {
                let url = config
                    .url
                    .as_deref()
                    .context("WebSocket transport requires a URL")?;
                Box::new(WebSocketTransport::connect(url).await?)
            }
            "sse-ide" => {
                let url = config
                    .url
                    .as_deref()
                    .context("SSE-IDE transport requires a URL")?;
                Box::new(SseIdeTransport::connect(url).await?)
            }
            "ws-ide" => {
                let url = config
                    .url
                    .as_deref()
                    .context("WS-IDE transport requires a URL")?;
                Box::new(WsIdeTransport::connect(url).await?)
            }
            "sdk" => {
                // SDK transport is channel-based; when used through config,
                // we create a pair and the caller must retrieve the server
                // ends separately. For config-driven usage we create the
                // channels with a reasonable buffer.
                let (transport, _req_rx, _resp_tx) = SdkTransport::pair(64);
                // NOTE: In practice the caller should use McpClient::from_sdk_channels
                // instead, but we support it here for config completeness.
                Box::new(transport)
            }
            _ => {
                // Default to stdio
                Box::new(
                    StdioTransport::spawn(&config.command, &config.args, &config.env).await?,
                )
            }
        };

        let mut client = Self {
            name: name.to_string(),
            transport,
            next_id: AtomicI64::new(1),
            server_capabilities: None,
        };

        // Perform initialization handshake
        client.initialize().await?;

        Ok(client)
    }

    /// Perform the MCP initialization handshake.
    async fn initialize(&mut self) -> Result<()> {
        let params = serde_json::json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {
                "roots": { "listChanged": true },
                "sampling": {}
            },
            "clientInfo": {
                "name": "claude-code",
                "version": env!("CARGO_PKG_VERSION")
            }
        });

        let response = self.request("initialize", Some(params)).await?;

        if let Some(result) = response.result {
            self.server_capabilities = result.get("capabilities").cloned();
            info!(
                "MCP server '{}' initialized (protocol: {})",
                self.name,
                result
                    .get("protocolVersion")
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown")
            );
        }

        // Send initialized notification
        self.notify("notifications/initialized", None).await?;

        Ok(())
    }

    /// Call a tool on the MCP server.
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let params = serde_json::json!({
            "name": name,
            "arguments": arguments,
        });

        let response = self.request("tools/call", Some(params)).await?;
        response
            .into_result()
            .map_err(|e| anyhow::anyhow!("Tool call failed: {}", e))
    }

    /// List all tools available on this server.
    pub async fn list_tools(&self) -> Result<Vec<McpToolDefinition>> {
        let response = self.request("tools/list", None).await?;
        let result = response
            .into_result()
            .map_err(|e| anyhow::anyhow!("List tools failed: {}", e))?;

        let tools: Vec<McpToolDefinition> = result
            .get("tools")
            .and_then(|t| serde_json::from_value(t.clone()).ok())
            .unwrap_or_default();

        Ok(tools)
    }

    /// List all resources available on this server.
    pub async fn list_resources(&self) -> Result<Vec<McpResource>> {
        let response = self.request("resources/list", None).await?;
        let result = response
            .into_result()
            .map_err(|e| anyhow::anyhow!("List resources failed: {}", e))?;

        let resources: Vec<McpResource> = result
            .get("resources")
            .and_then(|r| serde_json::from_value(r.clone()).ok())
            .unwrap_or_default();

        Ok(resources)
    }

    /// Read a specific resource by URI.
    pub async fn read_resource(&self, uri: &str) -> Result<McpResourceContent> {
        let params = serde_json::json!({ "uri": uri });
        let response = self.request("resources/read", Some(params)).await?;
        let result = response
            .into_result()
            .map_err(|e| anyhow::anyhow!("Read resource failed: {}", e))?;

        // The result contains a "contents" array; take the first entry
        let contents = result
            .get("contents")
            .and_then(|c| c.as_array())
            .context("Expected contents array in resource read response")?;

        let first = contents
            .first()
            .context("Resource read returned empty contents")?;

        let content: McpResourceContent = serde_json::from_value(first.clone())?;
        Ok(content)
    }

    /// List all prompts available on this server.
    pub async fn list_prompts(&self) -> Result<Vec<McpPromptDefinition>> {
        let response = self.request("prompts/list", None).await?;
        let result = response
            .into_result()
            .map_err(|e| anyhow::anyhow!("List prompts failed: {}", e))?;

        let prompts: Vec<McpPromptDefinition> = result
            .get("prompts")
            .and_then(|p| serde_json::from_value(p.clone()).ok())
            .unwrap_or_default();

        Ok(prompts)
    }

    /// Get a specific prompt by name, optionally with arguments.
    pub async fn get_prompt(
        &self,
        name: &str,
        arguments: Option<serde_json::Value>,
    ) -> Result<Vec<McpPromptMessage>> {
        let mut params = serde_json::json!({ "name": name });
        if let Some(args) = arguments {
            params["arguments"] = args;
        }
        let response = self.request("prompts/get", Some(params)).await?;
        let result = response
            .into_result()
            .map_err(|e| anyhow::anyhow!("Get prompt failed: {}", e))?;

        let messages: Vec<McpPromptMessage> = result
            .get("messages")
            .and_then(|m| serde_json::from_value(m.clone()).ok())
            .unwrap_or_default();

        Ok(messages)
    }

    /// Subscribe to updates for a resource.
    pub async fn subscribe_resource(&self, uri: &str) -> Result<()> {
        let params = serde_json::json!({ "uri": uri });
        let response = self.request("resources/subscribe", Some(params)).await?;
        response
            .into_result()
            .map_err(|e| anyhow::anyhow!("Subscribe failed: {}", e))?;
        Ok(())
    }

    /// Unsubscribe from resource updates.
    pub async fn unsubscribe_resource(&self, uri: &str) -> Result<()> {
        let params = serde_json::json!({ "uri": uri });
        let response = self
            .request("resources/unsubscribe", Some(params))
            .await?;
        response
            .into_result()
            .map_err(|e| anyhow::anyhow!("Unsubscribe failed: {}", e))?;
        Ok(())
    }

    /// Close the connection to the server.
    pub async fn close(self) -> Result<()> {
        self.transport.close().await
    }

    /// Check if the client is still connected.
    pub fn is_connected(&self) -> bool {
        self.transport.is_connected()
    }

    /// The server's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Send a JSON-RPC request and wait for the response.
    async fn request(
        &self,
        method: &str,
        params: Option<serde_json::Value>,
    ) -> Result<JsonRpcResponse> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let request = JsonRpcRequest::new(id, method, params);

        debug!("MCP request to '{}': {} (id={})", self.name, method, id);

        self.transport.send(&request).await
    }

    /// Send a JSON-RPC notification (no response expected).
    async fn notify(&self, method: &str, params: Option<serde_json::Value>) -> Result<()> {
        let request = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: crate::types::JsonRpcId::Number(0),
            method: method.to_string(),
            params,
        };

        // Fire-and-forget: notifications don't expect a response per JSON-RPC spec.
        if let Err(e) = self.transport.send_notification(&request).await {
            tracing::warn!("failed to send MCP notification '{}': {e}", method);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{McpTransport, SdkTransport};
    use crate::types::{JsonRpcId, JsonRpcRequest, JsonRpcResponse, McpToolDefinition};
    use serde_json::json;
    use async_trait::async_trait;

    // Helper: build a mock McpClient using the SdkTransport with a custom responder.
    // The responder closure receives requests and sends back responses.

    fn make_test_client(
        name: &str,
        transport: Box<dyn McpTransport>,
    ) -> McpClient {
        McpClient {
            name: name.to_string(),
            transport,
            next_id: std::sync::atomic::AtomicI64::new(1),
            server_capabilities: None,
        }
    }

    // --- name() accessor ---

    #[test]
    fn client_name_returns_configured_name() {
        let (transport, _req_rx, _resp_tx) = SdkTransport::pair(8);
        let client = make_test_client("my-server", Box::new(transport));
        assert_eq!(client.name(), "my-server");
    }

    #[test]
    fn client_name_empty_string() {
        let (transport, _req_rx, _resp_tx) = SdkTransport::pair(8);
        let client = make_test_client("", Box::new(transport));
        assert_eq!(client.name(), "");
    }

    // --- is_connected() ---

    #[test]
    fn client_is_connected_when_transport_connected() {
        let (transport, _req_rx, _resp_tx) = SdkTransport::pair(8);
        let client = make_test_client("server", Box::new(transport));
        assert!(client.is_connected());
    }

    // --- Tool list parsing ---

    #[test]
    fn parse_tools_list_response_extracts_tools() {
        // Given a tools/list JSON response, extract Vec<McpToolDefinition>
        let result_json = json!({
            "tools": [
                { "name": "search", "description": "Search the web", "input_schema": {} },
                { "name": "read_file", "description": "Read a file", "input_schema": {} }
            ]
        });

        let tools: Vec<McpToolDefinition> = result_json
            .get("tools")
            .and_then(|t| serde_json::from_value(t.clone()).ok())
            .unwrap_or_default();

        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name, "search");
        assert_eq!(tools[1].name, "read_file");
    }

    #[test]
    fn parse_tools_list_response_empty_tools() {
        let result_json = json!({ "tools": [] });
        let tools: Vec<McpToolDefinition> = result_json
            .get("tools")
            .and_then(|t| serde_json::from_value(t.clone()).ok())
            .unwrap_or_default();
        assert!(tools.is_empty());
    }

    #[test]
    fn parse_tools_list_response_missing_tools_key_defaults_empty() {
        let result_json = json!({});
        let tools: Vec<McpToolDefinition> = result_json
            .get("tools")
            .and_then(|t| serde_json::from_value(t.clone()).ok())
            .unwrap_or_default();
        assert!(tools.is_empty());
    }

    // --- Tool call result parsing ---

    #[test]
    fn parse_tool_call_result_success() {
        let response = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(1),
            result: Some(json!({ "content": [{ "type": "text", "text": "Hello" }] })),
            error: None,
        };

        let result = response.into_result().unwrap();
        let content = &result["content"][0];
        assert_eq!(content["type"], "text");
        assert_eq!(content["text"], "Hello");
    }

    #[test]
    fn parse_tool_call_result_error_returns_err() {
        let response = JsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: JsonRpcId::Number(1),
            result: None,
            error: Some(crate::types::JsonRpcError {
                code: -32603,
                message: "Internal error".to_string(),
                data: None,
            }),
        };

        let err = response.into_result().unwrap_err();
        assert_eq!(err.code, -32603);
        assert_eq!(err.message, "Internal error");
    }

    // --- Request building logic ---

    #[test]
    fn build_list_tools_request_has_correct_method() {
        let req = JsonRpcRequest::new(1, "tools/list", None);
        assert_eq!(req.method, "tools/list");
        assert!(req.params.is_none());
    }

    #[test]
    fn build_call_tool_request_has_correct_structure() {
        let params = json!({
            "name": "search",
            "arguments": { "query": "Rust programming" }
        });
        let req = JsonRpcRequest::new(2, "tools/call", Some(params));
        assert_eq!(req.method, "tools/call");
        let p = req.params.unwrap();
        assert_eq!(p["name"], "search");
        assert_eq!(p["arguments"]["query"], "Rust programming");
    }

    // --- Integration: sdk transport send/receive ---

    #[tokio::test]
    async fn client_list_tools_via_sdk_transport() {
        let (transport, mut req_rx, resp_tx) = SdkTransport::pair(16);
        let client = make_test_client("test-server", Box::new(transport));

        // Serve: handle initialize + initialized notification, then tools/list
        tokio::spawn(async move {
            let mut call_count = 0u32;
            while let Some(req) = req_rx.recv().await {
                call_count += 1;
                match req.method.as_str() {
                    "initialize" => {
                        let resp = JsonRpcResponse {
                            jsonrpc: "2.0".to_string(),
                            id: req.id.clone(),
                            result: Some(json!({ "protocolVersion": "2024-11-05", "capabilities": {} })),
                            error: None,
                        };
                        let _ = resp_tx.send(resp).await;
                    }
                    "notifications/initialized" => {
                        // Notifications don't need a response, but the client
                        // sends it as a request and ignores the response.
                        // We send a dummy response to unblock the channel.
                        let resp = JsonRpcResponse {
                            jsonrpc: "2.0".to_string(),
                            id: req.id.clone(),
                            result: Some(json!(null)),
                            error: None,
                        };
                        let _ = resp_tx.send(resp).await;
                    }
                    "tools/list" => {
                        let resp = JsonRpcResponse {
                            jsonrpc: "2.0".to_string(),
                            id: req.id.clone(),
                            result: Some(json!({
                                "tools": [
                                    { "name": "echo", "description": "Echo input", "input_schema": {} }
                                ]
                            })),
                            error: None,
                        };
                        let _ = resp_tx.send(resp).await;
                        return; // Done
                    }
                    _ => {}
                }
            }
        });

        let tools = client.list_tools().await.unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].name, "echo");
    }
}
