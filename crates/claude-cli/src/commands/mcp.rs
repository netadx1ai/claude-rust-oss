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

/// Run Claude Code as an MCP server over stdio (JSON-RPC 2.0 + Content-Length framing).
async fn serve() -> Result<()> {
    use std::sync::Arc;
    use tokio::io::{AsyncWriteExt, BufReader};
    use tokio::sync::Mutex;

    eprintln!("Claude Code MCP server starting on stdio...");

    let registry = claude_tools::register_builtin_tools();
    let perm_checker = Arc::new(claude_permissions::checker::PermissionChecker::new(
        claude_permissions::PermissionMode::Auto,
        vec![],
    ));
    let cwd = std::env::current_dir().unwrap_or_default();
    let session_id = uuid::Uuid::new_v4().to_string();

    let mut ctx = claude_tools::ToolContext {
        cwd: cwd.clone(),
        permission_checker: perm_checker,
        abort_signal: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        read_file_state: Arc::new(tokio::sync::RwLock::new(
            claude_tools::ReadFileState::default(),
        )),
        background_tasks: Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new())),
        session_id,
        os: std::env::consts::OS.to_string(),
        shell: std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string()),
        preferred_shell: None,
        agent_spawner: None,
        subagent_manager: None,
        team_name: None,
        denied_path_patterns: vec![],
        token_saver: false,
        mcp_manager: None,
        skill_registry: None,
        user_question_tx: None,
    };

    let stdin = tokio::io::stdin();
    let stdout = Arc::new(Mutex::new(tokio::io::stdout()));
    let mut reader = BufReader::new(stdin);

    loop {
        match read_mcp_message(&mut reader).await {
            Ok(msg) => {
                let response = handle_mcp_message(msg, &registry, &mut ctx).await;
                if let Some(resp) = response {
                    let body = serde_json::to_string(&resp).unwrap_or_default();
                    let framed = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
                    let mut out = stdout.lock().await;
                    let _ = out.write_all(framed.as_bytes()).await;
                    let _ = out.flush().await;
                }
            }
            Err(e) => {
                // EOF or read error → exit cleanly
                if !e.to_string().contains("EOF") && !e.to_string().contains("closed") {
                    eprintln!("MCP server read error: {e}");
                }
                break;
            }
        }
    }

    eprintln!("Claude Code MCP server exiting.");
    Ok(())
}

/// Read one Content-Length-framed JSON-RPC message from stdin.
async fn read_mcp_message(
    reader: &mut tokio::io::BufReader<tokio::io::Stdin>,
) -> anyhow::Result<serde_json::Value> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt};
    let mut content_length: Option<usize> = None;

    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            anyhow::bail!("EOF: stdin closed");
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("Content-Length: ") {
            content_length = Some(rest.trim().parse()?);
        }
    }

    let len = content_length
        .ok_or_else(|| anyhow::anyhow!("missing Content-Length header"))?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}

/// Dispatch one JSON-RPC message and return an optional response.
async fn handle_mcp_message(
    msg: serde_json::Value,
    registry: &claude_tools::ToolRegistry,
    ctx: &mut claude_tools::ToolContext,
) -> Option<serde_json::Value> {
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let id = msg.get("id").cloned();
    let params = msg.get("params").cloned().unwrap_or(serde_json::Value::Null);

    // Notifications (no id) → no response.
    let id = id?;

    let result: serde_json::Value = match method {
        "initialize" => mcp_initialize(),
        "ping" => serde_json::json!({}),
        "tools/list" => mcp_tools_list(registry),
        "tools/call" => mcp_tools_call(params, registry, ctx).await,
        "resources/list" => serde_json::json!({"resources": []}),
        "prompts/list" => serde_json::json!({"prompts": []}),
        _ => {
            return Some(serde_json::json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": format!("Method not found: {method}"),
                }
            }));
        }
    };

    Some(serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    }))
}

fn mcp_initialize() -> serde_json::Value {
    serde_json::json!({
        "protocolVersion": "2024-11-05",
        "serverInfo": {
            "name": "claude-code",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "capabilities": {
            "tools": {},
            "resources": {},
        },
    })
}

fn mcp_tools_list(registry: &claude_tools::ToolRegistry) -> serde_json::Value {
    let tools: Vec<serde_json::Value> = registry
        .iter()
        .filter(|t| t.is_enabled())
        .map(|t| {
            serde_json::json!({
                "name": t.name(),
                "description": t.description(),
                "inputSchema": t.input_schema(),
            })
        })
        .collect();
    serde_json::json!({"tools": tools})
}

async fn mcp_tools_call(
    params: serde_json::Value,
    registry: &claude_tools::ToolRegistry,
    ctx: &mut claude_tools::ToolContext,
) -> serde_json::Value {
    let tool_name = params
        .get("name")
        .and_then(|n| n.as_str())
        .unwrap_or("");
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or(serde_json::json!({}));

    let tool = match registry.get(tool_name) {
        Some(t) => t,
        None => {
            return serde_json::json!({
                "content": [{"type": "text", "text": format!("Unknown tool: {tool_name}")}],
                "isError": true,
            });
        }
    };

    // Validate input
    if let Err(e) = tool.validate_input(&arguments, ctx).await {
        return serde_json::json!({
            "content": [{"type": "text", "text": format!("Invalid input: {e}")}],
            "isError": true,
        });
    }

    // Execute
    match tool.execute(arguments, ctx).await {
        Ok(result) => tool_result_to_mcp(&result),
        Err(e) => serde_json::json!({
            "content": [{"type": "text", "text": format!("Tool error: {e:#}")}],
            "isError": true,
        }),
    }
}

fn tool_result_to_mcp(result: &claude_tools::ToolResult) -> serde_json::Value {
    match result {
        claude_tools::ToolResult::Text(text) => serde_json::json!({
            "content": [{"type": "text", "text": text}],
            "isError": false,
        }),
        claude_tools::ToolResult::Error(msg) => serde_json::json!({
            "content": [{"type": "text", "text": msg}],
            "isError": true,
        }),
        claude_tools::ToolResult::Image { media_type, data } => serde_json::json!({
            "content": [{
                "type": "image",
                "source": {
                    "type": "base64",
                    "mediaType": media_type,
                    "data": data,
                }
            }],
            "isError": false,
        }),
        claude_tools::ToolResult::Mixed(blocks) => {
            let content: Vec<serde_json::Value> = blocks
                .iter()
                .map(|b| match b {
                    claude_tools::ContentBlock::Text { text } => {
                        serde_json::json!({"type": "text", "text": text})
                    }
                    claude_tools::ContentBlock::Image { source } => {
                        serde_json::json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "mediaType": source.media_type,
                                "data": source.data,
                            }
                        })
                    }
                    _ => serde_json::json!({"type": "text", "text": "[unsupported block]"}),
                })
                .collect();
            serde_json::json!({"content": content, "isError": false})
        }
    }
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
