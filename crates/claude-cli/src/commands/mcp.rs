//! `claude mcp` subcommand — list, add, and remove MCP servers.

use anyhow::{bail, Context, Result};
use tracing::info;

use claude_config::dirs;
use claude_config::settings::SettingsManager;

use crate::cli::McpAction;

/// Run the `claude mcp` subcommand.
pub async fn run(action: &McpAction) -> Result<()> {
    match action {
        McpAction::List => list_servers().await,
        McpAction::Add {
            name,
            command,
            url,
            env_vars,
            scope,
        } => add_server(name, command.as_deref(), url.as_deref(), env_vars, scope).await,
        McpAction::Remove { name } => remove_server(name).await,
        McpAction::Serve => serve().await,
    }
}

/// Run Claude Code as an MCP server (not yet implemented).
async fn serve() -> Result<()> {
    // MCP server mode: expose Claude Code tools via MCP protocol over stdio.
    // This allows other MCP clients to use Claude Code's tools.
    eprintln!("Claude Code MCP server mode is not yet fully implemented.");
    eprintln!("For MCP client support, configure servers in ~/.claude/mcp_servers.json.");
    eprintln!("See: https://modelcontextprotocol.io/docs/concepts/servers");
    std::process::exit(1);
}

/// List all configured MCP servers.
async fn list_servers() -> Result<()> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let settings_mgr = SettingsManager::load(&cwd)
        .context("failed to load settings")?;

    let servers = settings_mgr.merged.mcp_servers.as_ref();

    match servers {
        Some(map) if !map.is_empty() => {
            println!("Configured MCP servers:\n");
            for (name, config) in map {
                let transport = if config.get("url").is_some() {
                    "sse"
                } else {
                    "stdio"
                };
                println!(
                    "  {name} ({transport})",
                );
                if let Some(cmd) = config.get("command").and_then(|v| v.as_str()) {
                    println!("    command: {cmd}");
                }
                if let Some(url) = config.get("url").and_then(|v| v.as_str()) {
                    println!("    url: {url}");
                }
                println!();
            }
        }
        _ => {
            println!("No MCP servers configured.");
            println!();
            println!("Add one with:");
            println!("  claude mcp add <name> --command \"npx -y @some/server\"");
        }
    }

    Ok(())
}

/// Add an MCP server to the user or project settings.
async fn add_server(
    name: &str,
    command: Option<&str>,
    url: Option<&str>,
    env_vars: &[String],
    scope: &str,
) -> Result<()> {
    if command.is_none() && url.is_none() {
        bail!("either --command or --url must be specified");
    }

    let mut server_config = serde_json::Map::new();

    if let Some(cmd) = command {
        // Parse command into command + args.
        let parts: Vec<&str> = cmd.split_whitespace().collect();
        if let Some((&prog, args)) = parts.split_first() {
            server_config.insert(
                "command".to_string(),
                serde_json::Value::String(prog.to_string()),
            );
            if !args.is_empty() {
                let args_val: Vec<serde_json::Value> = args
                    .iter()
                    .map(|a| serde_json::Value::String(a.to_string()))
                    .collect();
                server_config.insert("args".to_string(), serde_json::Value::Array(args_val));
            }
        }
    }

    if let Some(u) = url {
        server_config.insert("url".to_string(), serde_json::Value::String(u.to_string()));
    }

    // Parse environment variables.
    if !env_vars.is_empty() {
        let mut env_map = serde_json::Map::new();
        for kv in env_vars {
            if let Some((k, v)) = kv.split_once('=') {
                env_map.insert(k.to_string(), serde_json::Value::String(v.to_string()));
            } else {
                bail!("invalid env format: {kv:?} (expected KEY=VALUE)");
            }
        }
        server_config.insert(
            "env".to_string(),
            serde_json::Value::Object(env_map),
        );
    }

    // Load current settings and update.
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut settings_mgr = SettingsManager::load(&cwd)?;

    let mcp_servers = settings_mgr
        .merged
        .mcp_servers
        .get_or_insert_with(Default::default);
    mcp_servers.insert(
        name.to_string(),
        serde_json::Value::Object(server_config),
    );

    // Persist to the appropriate scope.
    match scope {
        "user" => {
            settings_mgr.save_user_settings()?;
        }
        "project" => {
            let path = dirs::project_repo_settings_file(&cwd);
            settings_mgr.merged.save_to_file(&path)?;
        }
        other => bail!("unknown scope: {other:?} (expected \"user\" or \"project\")"),
    }

    info!(name, scope, "added MCP server");
    println!("Added MCP server: {name} (scope: {scope})");
    Ok(())
}

/// Remove an MCP server from settings.
async fn remove_server(name: &str) -> Result<()> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut settings_mgr = SettingsManager::load(&cwd)?;

    let removed = settings_mgr
        .merged
        .mcp_servers
        .as_mut()
        .map(|m| m.remove(name).is_some())
        .unwrap_or(false);

    if !removed {
        bail!("MCP server {name:?} not found in settings");
    }

    settings_mgr.save_user_settings()?;
    info!(name, "removed MCP server");
    println!("Removed MCP server: {name}");
    Ok(())
}
