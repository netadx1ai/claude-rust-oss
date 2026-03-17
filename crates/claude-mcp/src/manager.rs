//! MCP connection manager for coordinating multiple servers.

use std::collections::HashMap;

use anyhow::{Context, Result};
use tracing::{debug, info, warn};

use crate::client::McpClient;
use crate::config::{self, McpServerConfig};
use crate::naming::mcp_tool_name;
use crate::types::McpToolDefinition;

/// A tool definition with its server provenance.
#[derive(Debug, Clone)]
pub struct McpToolWithServer {
    /// The namespaced tool name (mcp__server__tool).
    pub namespaced_name: String,
    /// The original tool definition from the server.
    pub definition: McpToolDefinition,
    /// The server that provides this tool.
    pub server_name: String,
}

/// Manages connections to all configured MCP servers.
pub struct McpManager {
    /// Connected clients indexed by server name.
    clients: HashMap<String, McpClient>,
    /// Cached tool list across all servers.
    tools: Vec<McpToolWithServer>,
    /// Aggregated instructions from all servers.
    instructions: Vec<String>,
}

impl McpManager {
    /// Create an empty manager with no connections.
    pub fn new() -> Self {
        Self {
            clients: HashMap::new(),
            tools: Vec::new(),
            instructions: Vec::new(),
        }
    }

    /// Discover MCP servers from config files and connect to all of them.
    pub async fn discover_and_connect() -> Result<Self> {
        let configs = config::discover_configs()?;
        let mut manager = Self::new();

        for (name, config) in &configs {
            match McpClient::connect(name, config).await {
                Ok(client) => {
                    info!("Connected to MCP server: {}", name);
                    manager.clients.insert(name.clone(), client);
                }
                Err(e) => {
                    warn!("Failed to connect to MCP server '{}': {}", name, e);
                }
            }
        }

        // Collect tools from all connected servers
        manager.refresh_tools().await?;

        Ok(manager)
    }

    /// Connect to a specific MCP server and add it to the manager.
    pub async fn connect_server(
        &mut self,
        name: &str,
        config: &McpServerConfig,
    ) -> Result<()> {
        let client = McpClient::connect(name, config)
            .await
            .with_context(|| format!("Connecting to MCP server: {}", name))?;

        self.clients.insert(name.to_string(), client);

        // Refresh the tools list
        self.refresh_tools().await?;

        Ok(())
    }

    /// Refresh the cached tool list from all connected servers.
    pub async fn refresh_tools(&mut self) -> Result<()> {
        let mut all_tools = Vec::new();

        for (server_name, client) in &self.clients {
            match client.list_tools().await {
                Ok(tools) => {
                    for tool in tools {
                        let namespaced = mcp_tool_name(server_name, &tool.name);
                        all_tools.push(McpToolWithServer {
                            namespaced_name: namespaced,
                            definition: tool,
                            server_name: server_name.clone(),
                        });
                    }
                }
                Err(e) => {
                    warn!(
                        "Failed to list tools from MCP server '{}': {}",
                        server_name, e
                    );
                }
            }
        }

        debug!("Collected {} tools from {} MCP servers", all_tools.len(), self.clients.len());
        self.tools = all_tools;
        Ok(())
    }

    /// Get all available tools across all connected servers.
    pub fn tools(&self) -> &[McpToolWithServer] {
        &self.tools
    }

    /// Get all aggregated instructions.
    pub fn instructions(&self) -> &[String] {
        &self.instructions
    }

    /// Call a tool by its namespaced name.
    pub async fn call_tool(
        &self,
        namespaced_name: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        // Find the tool
        let tool = self
            .tools
            .iter()
            .find(|t| t.namespaced_name == namespaced_name)
            .with_context(|| format!("Unknown MCP tool: {}", namespaced_name))?;

        // Find the client
        let client = self
            .clients
            .get(&tool.server_name)
            .with_context(|| {
                format!(
                    "MCP server '{}' not connected (for tool {})",
                    tool.server_name, namespaced_name
                )
            })?;

        client
            .call_tool(&tool.definition.name, arguments)
            .await
    }

    /// Check health of all connected servers.
    pub fn check_health(&self) -> HashMap<String, bool> {
        self.clients
            .iter()
            .map(|(name, client)| (name.clone(), client.is_connected()))
            .collect()
    }

    /// Get the list of connected server names.
    pub fn server_names(&self) -> Vec<&str> {
        self.clients.keys().map(|s| s.as_str()).collect()
    }

    /// Disconnect a specific server.
    pub async fn disconnect_server(&mut self, name: &str) -> Result<()> {
        if let Some(client) = self.clients.remove(name) {
            client.close().await?;
            // Refresh tools to remove the disconnected server's tools
            self.tools.retain(|t| t.server_name != name);
        }
        Ok(())
    }

    /// Disconnect all servers and clean up.
    pub async fn shutdown(self) -> Result<()> {
        for (name, client) in self.clients {
            debug!("Disconnecting MCP server: {}", name);
            if let Err(e) = client.close().await {
                warn!("Error closing MCP server '{}': {}", name, e);
            }
        }
        Ok(())
    }

    /// Begin an OAuth flow for a server that requires it.
    ///
    /// Returns the authorization URL that the user should open in a browser.
    pub fn begin_oauth_flow(&self, _server_name: &str) -> Result<String> {
        // OAuth flow is server-specific and typically involves:
        // 1. Getting the authorization URL from the server
        // 2. Opening it in the user's browser
        // 3. Handling the callback with the authorization code
        // 4. Exchanging the code for tokens
        anyhow::bail!("OAuth flow not yet implemented for MCP servers")
    }
}

impl Default for McpManager {
    fn default() -> Self {
        Self::new()
    }
}
