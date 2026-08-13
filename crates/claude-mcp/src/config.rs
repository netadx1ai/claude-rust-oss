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
/// Searches in order (later sources override earlier ones):
/// 1. User-global: `~/.claude/.mcp.json`
/// 2. Project-level: `.mcp.json` in the current directory
/// 3. Settings.json `mcp_servers` (written by `clauderust mcp add`)
pub fn discover_configs() -> Result<HashMap<String, McpServerConfig>> {
    let mut all_configs = HashMap::new();

    // User-global .mcp.json (loaded first, can be overridden by project)
    let user_config_path = claude_config::dirs::claude_dir().join(".mcp.json");
    if let Some(configs) = load_config_file(&user_config_path)? {
        debug!("Loaded {} MCP servers from user .mcp.json", configs.len());
        all_configs.extend(configs);
    }

    // Project-level .mcp.json (overrides user-global)
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let project_config_path = cwd.join(".mcp.json");
    if let Some(configs) = load_config_file(&project_config_path)? {
        debug!(
            "Loaded {} MCP servers from project .mcp.json",
            configs.len()
        );
        all_configs.extend(configs);
    }

    // Also load from settings.json mcp_servers (written by `clauderust mcp add`).
    // Settings entries override .mcp.json entries with the same name.
    match claude_config::settings::SettingsManager::load(&cwd) {
        Ok(settings_mgr) => {
            if let Some(ref servers) = settings_mgr.merged.mcp_servers {
                for (name, value) in servers {
                    match serde_json::from_value::<McpServerConfig>(value.clone()) {
                        Ok(config) => {
                            debug!("Loaded MCP server '{}' from settings.json", name);
                            all_configs.insert(name.clone(), config);
                        }
                        Err(e) => {
                            debug!(
                                "Skipping MCP server '{}' from settings.json: {}",
                                name, e
                            );
                        }
                    }
                }
            }
        }
        Err(e) => {
            debug!("Could not load settings for MCP discovery: {}", e);
        }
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

    #[test]
    fn mcp_server_config_default_transport_is_stdio() {
        let json = r#"{"command": "python3"}"#;
        let config: McpServerConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.type_, "stdio");
    }

    #[test]
    fn mcp_server_config_sse_type_parses_correctly() {
        let json = r#"{"command": "node", "type": "sse", "url": "http://localhost:8080/sse"}"#;
        let config: McpServerConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.type_, "sse");
        assert_eq!(config.url.as_deref(), Some("http://localhost:8080/sse"));
    }

    #[test]
    fn mcp_server_config_stdio_type_explicit() {
        let json = r#"{"command": "mcp-server", "type": "stdio"}"#;
        let config: McpServerConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.type_, "stdio");
        assert!(config.url.is_none());
    }

    #[test]
    fn mcp_server_config_env_vars_parse() {
        let json = r#"{
            "command": "npx",
            "env": {
                "API_KEY": "secret",
                "DEBUG": "true",
                "PORT": "3000"
            }
        }"#;
        let config: McpServerConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.env.get("API_KEY").unwrap(), "secret");
        assert_eq!(config.env.get("DEBUG").unwrap(), "true");
        assert_eq!(config.env.get("PORT").unwrap(), "3000");
        assert_eq!(config.env.len(), 3);
    }

    #[test]
    fn mcp_server_config_multiple_args() {
        let json = r#"{"command": "npx", "args": ["-y", "@my-scope/mcp-server", "--port", "9000"]}"#;
        let config: McpServerConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.args.len(), 4);
        assert_eq!(config.args[0], "-y");
        assert_eq!(config.args[3], "9000");
    }

    #[test]
    fn mcp_config_file_empty_servers_list() {
        let json = r#"{"mcpServers": {}}"#;
        let config: McpConfigFile = serde_json::from_str(json).unwrap();
        assert!(config.mcp_servers.is_empty());
    }

    #[test]
    fn mcp_config_file_missing_mcp_servers_key() {
        let json = r#"{}"#;
        let config: McpConfigFile = serde_json::from_str(json).unwrap();
        assert!(config.mcp_servers.is_empty());
    }

    #[test]
    fn mcp_config_file_get_server_by_name() {
        let json = r#"{
            "mcpServers": {
                "filesystem": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-filesystem"] },
                "github": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"] }
            }
        }"#;
        let config: McpConfigFile = serde_json::from_str(json).unwrap();
        let fs = config.mcp_servers.get("filesystem");
        assert!(fs.is_some());
        assert_eq!(fs.unwrap().command, "npx");
        assert!(config.mcp_servers.get("nonexistent").is_none());
    }

    #[test]
    fn mcp_config_file_server_names_accessible() {
        let json = r#"{
            "mcpServers": {
                "server-a": { "command": "cmd-a" },
                "server-b": { "command": "cmd-b" },
                "server-c": { "command": "cmd-c" }
            }
        }"#;
        let config: McpConfigFile = serde_json::from_str(json).unwrap();
        assert_eq!(config.mcp_servers.len(), 3);
        assert!(config.mcp_servers.contains_key("server-a"));
        assert!(config.mcp_servers.contains_key("server-b"));
        assert!(config.mcp_servers.contains_key("server-c"));
    }

    #[test]
    fn load_config_dir_nonexistent_returns_none() {
        let result = load_config_dir(Path::new("/nonexistent/directory")).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn mcp_server_config_serializes_type_as_type_field() {
        let config = McpServerConfig {
            command: "node".to_string(),
            args: vec![],
            env: HashMap::new(),
            type_: "sse".to_string(),
            url: Some("http://localhost:3000/sse".to_string()),
        };
        let value = serde_json::to_value(&config).unwrap();
        // The "type_" field should serialize as "type" (due to rename)
        assert_eq!(value["type"], "sse");
        assert!(value.get("type_").is_none(), "should not have type_ key");
    }
}
