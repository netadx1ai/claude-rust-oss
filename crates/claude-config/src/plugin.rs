//! Plugin system stub for Claude Code.
//!
//! Provides manifest parsing and plugin discovery for the `.claude-plugin/`
//! convention.

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// A parsed plugin manifest (`plugin.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    /// Manifest schema version (e.g. "1").
    pub manifest_version: String,

    /// Human-readable plugin name.
    pub name: String,

    /// Semver version string.
    pub version: String,

    /// Optional description of the plugin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    /// Server configuration for the plugin runtime.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<PluginServer>,

    /// Tools exposed by this plugin.
    #[serde(default)]
    pub tools: Vec<PluginTool>,

    /// Prompts provided by this plugin.
    #[serde(default)]
    pub prompts: Vec<PluginPrompt>,

    /// User-configurable settings schema (freeform JSON).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_config: Option<serde_json::Value>,
}

/// Server runtime configuration for a plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginServer {
    /// Runtime type: "node", "python", "binary", etc.
    #[serde(rename = "type")]
    pub type_: String,

    /// Entry point path relative to the plugin directory.
    pub entry_point: String,

    /// Optional MCP server configuration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp_config: Option<serde_json::Value>,
}

/// A tool definition exposed by a plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginTool {
    /// Tool name (must be unique within the plugin).
    pub name: String,

    /// Human-readable description of what the tool does.
    pub description: String,
}

/// A prompt template provided by a plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginPrompt {
    /// Prompt name / identifier.
    pub name: String,

    /// The prompt text / template.
    pub text: String,
}

/// Load a plugin manifest from a plugin directory.
///
/// Expects the manifest at `<dir>/.claude-plugin/plugin.json`.
pub fn load_plugin_manifest(dir: &Path) -> Result<PluginManifest> {
    let manifest_path = dir.join(".claude-plugin").join("plugin.json");
    let content = std::fs::read_to_string(&manifest_path)
        .with_context(|| format!("failed to read plugin manifest: {}", manifest_path.display()))?;
    let manifest: PluginManifest = serde_json::from_str(&content)
        .with_context(|| format!("failed to parse plugin manifest: {}", manifest_path.display()))?;
    Ok(manifest)
}

/// Discover installed plugins in a plugins directory.
///
/// Scans each subdirectory of `plugins_dir` for a `.claude-plugin/plugin.json`
/// manifest. Returns all successfully parsed manifests; invalid manifests are
/// logged and skipped.
pub fn discover_plugins(plugins_dir: &Path) -> Vec<PluginManifest> {
    let mut plugins = Vec::new();

    let entries = match std::fs::read_dir(plugins_dir) {
        Ok(entries) => entries,
        Err(_) => return plugins,
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        match load_plugin_manifest(&path) {
            Ok(manifest) => plugins.push(manifest),
            Err(e) => {
                tracing::debug!(
                    "skipping plugin directory {}: {}",
                    path.display(),
                    e
                );
            }
        }
    }

    plugins
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_manifest_json() {
        let json = r#"{
            "manifestVersion": "1",
            "name": "test-plugin",
            "version": "0.1.0",
            "description": "A test plugin",
            "server": {
                "type": "node",
                "entryPoint": "index.js"
            },
            "tools": [
                { "name": "my_tool", "description": "Does things" }
            ],
            "prompts": [
                { "name": "greet", "text": "Hello, {{name}}!" }
            ]
        }"#;

        let manifest: PluginManifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.name, "test-plugin");
        assert_eq!(manifest.manifest_version, "1");
        assert_eq!(manifest.version, "0.1.0");
        assert_eq!(manifest.description.as_deref(), Some("A test plugin"));

        let server = manifest.server.unwrap();
        assert_eq!(server.type_, "node");
        assert_eq!(server.entry_point, "index.js");

        assert_eq!(manifest.tools.len(), 1);
        assert_eq!(manifest.tools[0].name, "my_tool");

        assert_eq!(manifest.prompts.len(), 1);
        assert_eq!(manifest.prompts[0].name, "greet");
    }

    #[test]
    fn parse_minimal_manifest() {
        let json = r#"{
            "manifestVersion": "1",
            "name": "minimal",
            "version": "0.0.1"
        }"#;

        let manifest: PluginManifest = serde_json::from_str(json).unwrap();
        assert_eq!(manifest.name, "minimal");
        assert!(manifest.server.is_none());
        assert!(manifest.tools.is_empty());
        assert!(manifest.prompts.is_empty());
        assert!(manifest.user_config.is_none());
    }

    #[test]
    fn discover_returns_empty_for_missing_dir() {
        let plugins = discover_plugins(Path::new("/nonexistent/path"));
        assert!(plugins.is_empty());
    }

    #[test]
    fn load_and_discover_from_temp_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let plugin_dir = tmp.path().join("my-plugin").join(".claude-plugin");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.json"),
            r#"{"manifestVersion":"1","name":"my-plugin","version":"1.0.0"}"#,
        )
        .unwrap();

        // Test load_plugin_manifest
        let manifest = load_plugin_manifest(&tmp.path().join("my-plugin")).unwrap();
        assert_eq!(manifest.name, "my-plugin");

        // Test discover_plugins
        let plugins = discover_plugins(tmp.path());
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].name, "my-plugin");
    }
}
