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
    JsonRpcRequest, JsonRpcResponse, McpResource, McpResourceContent, McpToolDefinition,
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
        let notification = crate::types::JsonRpcNotification {
            jsonrpc: "2.0".to_string(),
            method: method.to_string(),
            params,
        };

        // For stdio, we send it as a line; for SSE, as a POST.
        // We reuse the transport's send but with a pseudo-request.
        // In practice, notifications don't expect a response, but the transport
        // layer handles this at the protocol level.
        let request = JsonRpcRequest {
            jsonrpc: "2.0".to_string(),
            id: crate::types::JsonRpcId::Number(0),
            method: notification.method,
            params: notification.params,
        };

        // Send and ignore the response for notifications
        let _ = self.transport.send(&request).await;
        Ok(())
    }
}
