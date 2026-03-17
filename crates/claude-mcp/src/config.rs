//! MCP server configuration loading.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tracing::debug;

/// Configuration for a single MCP server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerConfig {
    /// The command to run (e.g., "npx", "python").
    pub command: String,
    /// Arguments to the command.
    #[serde(default)]
    pub args: Vec<String>,
    /// Environment variables to set.
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// Transport type: "stdio" or "sse".
    #[serde(rename = "type", default = "default_transport_type")]
    pub type_: String,
    /// SSE URL (only for type "sse").
    #[serde(default)]
    pub url: Option<String>,
}

fn default_transport_type() -> String {
    "stdio".to_string()
}

/// The top-level structure of an .mcp.json file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpConfigFile {
    /// Server configurations keyed by server name.
    #[serde(default, rename = "mcpServers")]
    pub mcp_servers: HashMap<String, McpServerConfig>,
}

/// Discover and load MCP server configurations from all standard locations.
///
/// Searches in order:
/// 1. Project-level: .mcp.json in the current directory
/// 2. User-global: ~/.claude/.mcp.json
pub fn discover_configs() -> Result<HashMap<String, McpServerConfig>> {
    let mut all_configs = HashMap::new();

    // User-global config (loaded first, can be overridden by project)
    let user_config_path = claude_config::dirs::claude_dir().join(".mcp.json");
    if let Some(configs) = load_config_file(&user_config_path)? {
        debug!(
            "Loaded {} MCP servers from user config",
            configs.len()
        );
        all_configs.extend(configs);
    }

    // Project-level config (overrides user-global)
    let project_config_path = std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".mcp.json");
    if let Some(configs) = load_config_file(&project_config_path)? {
        debug!(
            "Loaded {} MCP servers from project config",
            configs.len()
        );
        all_configs.extend(configs);
    }

    Ok(all_configs)
}

/// Load MCP configs from a specific file path.
pub fn load_config_file(path: &Path) -> Result<Option<HashMap<String, McpServerConfig>>> {
    if !path.exists() {
        return Ok(None);
    }

    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Reading MCP config: {}", path.display()))?;

    let config: McpConfigFile = serde_json::from_str(&content)
        .with_context(|| format!("Parsing MCP config: {}", path.display()))?;

    Ok(Some(config.mcp_servers))
}

/// Load MCP configs from a specific directory (looks for .mcp.json in it).
pub fn load_config_dir(dir: &Path) -> Result<Option<HashMap<String, McpServerConfig>>> {
    let config_path = dir.join(".mcp.json");
    load_config_file(&config_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_server_config_deserialize_minimal() {
        let json = r#"{"command": "npx"}"#;
        let config: McpServerConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.command, "npx");
        assert!(config.args.is_empty());
        assert!(config.env.is_empty());
        assert_eq!(config.type_, "stdio");
        assert!(config.url.is_none());
    }

    #[test]
    fn mcp_server_config_deserialize_full() {
        let json = r#"{
            "command": "python",
            "args": ["-m", "my_server"],
            "env": {"API_KEY": "test123"},
            "type": "sse",
            "url": "http://localhost:3000/sse"
        }"#;
        let config: McpServerConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.command, "python");
        assert_eq!(config.args, vec!["-m", "my_server"]);
        assert_eq!(config.env.get("API_KEY").unwrap(), "test123");
        assert_eq!(config.type_, "sse");
        assert_eq!(config.url.as_deref(), Some("http://localhost:3000/sse"));
    }

    #[test]
    fn mcp_config_file_deserialize() {
        let json = r#"{
            "mcpServers": {
                "memorix": {
                    "command": "npx",
                    "args": ["-y", "memorix-server"]
                },
                "slack": {
                    "command": "node",
                    "args": ["slack-server.js"],
                    "env": {"SLACK_TOKEN": "xoxb-test"}
                }
            }
        }"#;
        let config: McpConfigFile = serde_json::from_str(json).unwrap();
        assert_eq!(config.mcp_servers.len(), 2);
        assert!(config.mcp_servers.contains_key("memorix"));
        assert!(config.mcp_servers.contains_key("slack"));
        assert_eq!(config.mcp_servers["memorix"].command, "npx");
    }

    #[test]
    fn mcp_config_file_deserialize_empty() {
        let json = r#"{}"#;
        let config: McpConfigFile = serde_json::from_str(json).unwrap();
        assert!(config.mcp_servers.is_empty());
    }

    #[test]
    fn load_config_file_nonexistent_returns_none() {
        let result = load_config_file(Path::new("/nonexistent/path/.mcp.json")).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn mcp_server_config_roundtrip_serde() {
        let config = McpServerConfig {
            command: "npx".to_string(),
            args: vec!["-y".to_string(), "server".to_string()],
            env: HashMap::from([("KEY".to_string(), "value".to_string())]),
            type_: "stdio".to_string(),
            url: None,
        };
        let json = serde_json::to_string(&config).unwrap();
        let deserialized: McpServerConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.command, "npx");
        assert_eq!(deserialized.args.len(), 2);
        assert_eq!(deserialized.env.get("KEY").unwrap(), "value");
    }
}
