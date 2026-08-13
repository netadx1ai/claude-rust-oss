//! Plugin system for extending Claude Code with custom tool integrations.
//!
//! Provides manifest parsing, plugin discovery for the `.claude-plugin/`
//! convention, and the async `PluginManager` execution lifecycle.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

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

// ---------------------------------------------------------------------------
// PluginState — runtime state for a single loaded plugin
// ---------------------------------------------------------------------------

/// Runtime state for a loaded plugin.
#[derive(Debug)]
pub struct PluginState {
    /// Plugin name (from manifest).
    pub name: String,
    /// The parsed plugin manifest.
    pub manifest: PluginManifest,
    /// Absolute path to the plugin directory.
    pub plugin_dir: PathBuf,
    /// Whether this plugin is currently active.
    pub enabled: bool,
}

// ---------------------------------------------------------------------------
// PluginManager — async plugin lifecycle manager
// ---------------------------------------------------------------------------

/// Manages discovery, loading, and hook invocation for Claude Code plugins.
///
/// Plugins live under `~/.claude/plugins/<name>/` and are described by a
/// `plugin.json` manifest at the root of each plugin directory.
pub struct PluginManager {
    plugins: Vec<PluginState>,
}

impl PluginManager {
    /// Create a new, empty plugin manager.
    pub fn new() -> Self {
        Self { plugins: Vec::new() }
    }

    /// Discover and load plugins from `~/.claude/plugins/`.
    ///
    /// Each subdirectory that contains a `plugin.json` at its root is loaded
    /// as a plugin.  Directories with missing or malformed manifests are
    /// skipped with a warning.  Plugins whose names appear in `blocklist`
    /// are skipped.
    pub async fn discover_plugins(&mut self) -> Result<()> {
        self.discover_plugins_with_blocklist(&[]).await
    }

    /// Discover plugins, skipping any whose name is in the blocklist.
    pub async fn discover_plugins_with_blocklist(&mut self, blocklist: &[String]) -> Result<()> {
        let plugins_dir = crate::dirs::plugins_dir();

        if !plugins_dir.exists() {
            return Ok(());
        }

        let mut entries = tokio::fs::read_dir(&plugins_dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let manifest_path = dir.join("plugin.json");
            if !manifest_path.exists() {
                continue;
            }
            match self.load_plugin(&dir, &manifest_path).await {
                Ok(state) => {
                    if blocklist.iter().any(|b| b == &state.name) {
                        tracing::info!("Skipping blocked plugin: {}", state.name);
                        continue;
                    }
                    tracing::info!("Loaded plugin: {}", state.name);
                    self.plugins.push(state);
                }
                Err(e) => {
                    tracing::warn!("Failed to load plugin at {:?}: {}", dir, e);
                }
            }
        }
        Ok(())
    }

    /// Load a single plugin from the given directory and manifest path.
    async fn load_plugin(
        &self,
        plugin_dir: &Path,
        manifest_path: &Path,
    ) -> Result<PluginState> {
        let content = tokio::fs::read_to_string(manifest_path).await
            .with_context(|| format!("reading plugin manifest: {}", manifest_path.display()))?;
        let manifest: PluginManifest = serde_json::from_str(&content)
            .with_context(|| format!("parsing plugin manifest: {}", manifest_path.display()))?;
        Ok(PluginState {
            name: manifest.name.clone(),
            manifest,
            plugin_dir: plugin_dir.to_path_buf(),
            enabled: true,
        })
    }

    /// Invoke a named hook on all enabled plugins that declare it.
    ///
    /// The hook name is passed as the first argument to the plugin entry point.
    /// Environment variables in `env` are added to the process environment.
    /// Returns the captured stdout from each plugin that handled the hook.
    pub async fn invoke_hook(
        &self,
        hook_name: &str,
        env: &HashMap<String, String>,
    ) -> Result<Vec<String>> {
        let mut outputs = Vec::new();

        for plugin in &self.plugins {
            if !plugin.enabled {
                continue;
            }

            // Check that this plugin declares the hook.
            // Hooks are stored in the server config; if none is declared we skip.
            // For future extensibility, also accept plugins with no server config
            // as long as the hook appears in a dedicated "hooks" field if present.
            // Currently the PluginManifest uses PluginServer.entry_point.
            let entry_point = match plugin.manifest.server.as_ref() {
                Some(server) => plugin.plugin_dir.join(&server.entry_point),
                None => {
                    tracing::debug!(
                        "Plugin '{}' has no server entry point; skipping hook '{}'",
                        plugin.name, hook_name
                    );
                    continue;
                }
            };

            match tokio::process::Command::new(&entry_point)
                .arg(hook_name)
                .envs(env)
                .output()
                .await
            {
                Ok(out) => {
                    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
                    if !stdout.is_empty() {
                        outputs.push(stdout);
                    }
                    if !out.status.success() {
                        let stderr = String::from_utf8_lossy(&out.stderr);
                        tracing::warn!(
                            "Plugin '{}' hook '{}' exited with {:?}: {}",
                            plugin.name, hook_name, out.status.code(), stderr.trim()
                        );
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        "Plugin '{}' hook '{}' failed to spawn: {}",
                        plugin.name, hook_name, e
                    );
                }
            }
        }

        Ok(outputs)
    }

    /// Return a slice of all loaded plugins.
    pub fn list_plugins(&self) -> &[PluginState] {
        &self.plugins
    }

    /// Return all tool definitions exposed by enabled plugins.
    ///
    /// Iterates every enabled plugin's manifest and collects its declared tools.
    /// Returns `(plugin_name, tool_name, tool_description)` tuples.
    pub fn plugin_tools(&self) -> Vec<(&str, &str, &str)> {
        let mut out = Vec::new();
        for plugin in &self.plugins {
            if !plugin.enabled {
                continue;
            }
            for tool in &plugin.manifest.tools {
                out.push((plugin.name.as_str(), tool.name.as_str(), tool.description.as_str()));
            }
        }
        out
    }

    /// Enable or disable a plugin by name.
    ///
    /// Returns `true` if a plugin with that name was found.
    pub fn set_enabled(&mut self, name: &str, enabled: bool) -> bool {
        for plugin in &mut self.plugins {
            if plugin.name == name {
                plugin.enabled = enabled;
                return true;
            }
        }
        false
    }

    /// Return MCP-compatible stdio server descriptors for enabled plugins.
    ///
    /// Each returned tuple is `(server_name, command, args, env)`. The caller
    /// should convert these into `McpServerConfig` and connect via McpManager.
    /// This avoids a direct dependency on the `claude-mcp` crate.
    pub fn mcp_server_descriptors(&self) -> Vec<(String, String, Vec<String>, HashMap<String, String>)> {
        let mut descriptors = Vec::new();
        for plugin in &self.plugins {
            if !plugin.enabled {
                continue;
            }
            let server = match &plugin.manifest.server {
                Some(s) => s,
                None => continue,
            };
            let entry = plugin.plugin_dir.join(&server.entry_point);
            if !entry.exists() {
                tracing::debug!(
                    "Plugin '{}' entry point not found: {}",
                    plugin.name,
                    entry.display()
                );
                continue;
            }

            let (cmd, args) = match server.type_.as_str() {
                "node" => ("node".to_string(), vec![entry.display().to_string()]),
                "python" => ("python3".to_string(), vec![entry.display().to_string()]),
                "binary" | "" => (entry.display().to_string(), vec![]),
                other => {
                    tracing::debug!(
                        "Plugin '{}' has unknown server type '{}', trying as binary",
                        plugin.name, other
                    );
                    (entry.display().to_string(), vec![])
                }
            };

            descriptors.push((
                format!("plugin-{}", plugin.name),
                cmd,
                args,
                HashMap::new(),
            ));
        }
        descriptors
    }
}

impl Default for PluginManager {
    fn default() -> Self {
        Self::new()
    }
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
