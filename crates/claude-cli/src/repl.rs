//! Main interactive REPL mode.
//!
//! Initialises every subsystem, wires the agent loop (with real tool execution)
//! to the TUI via channels, and runs both concurrently until the user exits or
//! Ctrl-C is pressed.
//!
//! The agent loop uses `claude_core::AgentLoop` which dispatches tool calls
//! through `claude_tools::ToolRegistry`, so tools like Bash, Read, Edit, Write,
//! Glob, Grep, etc. actually execute and return real content.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anyhow::{Context, Result};
use async_trait::async_trait;
use tokio::sync::mpsc;
use tracing::{debug, info};

use claude_agent::{SubagentConfig, SubagentManager, SubagentRunner};
use claude_api::client::{AnthropicClient, ClientConfig};
use claude_api::request::SystemPrompt;
use claude_api::{AnyClient, RetryConfig, ToolDefinition};
use claude_config::auth::{resolve_auth, AuthMethod, OAuthConfig};
use claude_config::claude_md::discover_claude_md;
use claude_config::dirs;
use claude_config::env::EnvVars;
use claude_config::models::{default_model, ModelId};
use claude_config::settings::SettingsManager;
use claude_config::TokenManager;
use claude_core::agent_loop::{AgentLoop, AgentLoopConfig, ExitReason, PermissionResponseAction};
use claude_core::compaction::CompactionConfig;
use claude_core::conversation::Conversation;
use claude_core::events::{self, AgentEvent};
use claude_core::{RelayConfig, start_remote_host};
use claude_permissions::PermissionChecker;
use claude_prompt::builder::{MemoryMode, PromptBuildParams, enrich_tool_description};
use claude_prompt::context::build_system_reminder_with_options;
use claude_prompt::git_status::capture_git_status;
use claude_skills::hooks::{HookRunner, HookType};
use claude_skills::loader::{load_project_skills, load_user_skills};
use claude_skills::registry::register_builtin_skills;
use claude_tools::ToolPromptContext;
use claude_tools::agent::{AgentSpawnRequest, AgentSpawnResult, AgentSpawner};
use claude_tui::app::App;
use claude_tui::events::AgentEvent as TuiAgentEvent;
use claude_tui::permission::PermissionResponse;
use claude_tui::slash::{ControlCommand, UserMessage};
use claude_tui::theme::Theme;

use claude_memory::{MemoryBackendWrapper, MemoryConfig, create_memory_backend};

use crate::cli::Cli;

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Run the interactive REPL.
pub async fn run(cli: &Cli, permission_mode: claude_permissions::PermissionMode) -> Result<()> {
    // -- 1. Working directory & settings -------------------------------------
    let cwd = std::env::current_dir().context("failed to determine working directory")?;
    dirs::ensure_dirs().ok(); // best-effort
    // Ensure global project dir exists (needed for settings loading).
    let global_proj_dir = dirs::project_dir(&cwd);
    dirs::ensure_project_dirs(&global_proj_dir).ok();

    info!(cwd = %cwd.display(), "initialising REPL");

    // -- 2. Load & merge settings --------------------------------------------
    let mut settings_mgr = SettingsManager::load(&cwd).context("failed to load settings")?;
    apply_cli_overrides(cli, &mut settings_mgr);
    let settings = settings_mgr.merged.clone();

    // Resolve effective project directory: workspace-local or global.
    let workspace_local = settings.workspace_local.unwrap_or(false);
    let _proj_dir = dirs::resolve_project_dir(&cwd, workspace_local);
    if workspace_local {
        dirs::ensure_project_dirs(&_proj_dir).ok();
    }

    debug!(?settings, "merged settings");

    // -- 3. Resolve authentication -------------------------------------------
    let auth = resolve_auth().await.context(
        "no authentication credentials found. Set ANTHROPIC_API_KEY, \
         or run `clauderust login`.",
    )?;
    info!(method = ?auth.method, "authenticated");

    // -- 3b. Create TokenManager for OAuth auto-refresh -----------------------
    let token_manager: Option<Arc<TokenManager>> = if auth.method == AuthMethod::OAuth {
        Some(TokenManager::new(auth.clone(), OAuthConfig::claude_ai()))
    } else {
        None
    };

    // -- 4. Create API client ------------------------------------------------
    let base_url = EnvVars::api_base_url()
        .or_else(|| settings.api_base_url.clone())
        .unwrap_or_else(|| "https://api.anthropic.com".to_string());
    debug!(base_url = %base_url, "resolved API base URL");

    let auth_method = match auth.method {
        claude_config::auth::AuthMethod::ApiKey => claude_api::ClientAuthMethod::ApiKey,
        _ => claude_api::ClientAuthMethod::Bearer,
    };

    // Determine provider from environment variables
    let provider = if let Ok(region) = std::env::var("AWS_BEDROCK_REGION") {
        claude_api::Provider::Bedrock { region }
    } else if let Ok(project_id) = std::env::var("GCP_VERTEX_PROJECT_ID") {
        let location = std::env::var("GCP_VERTEX_LOCATION").unwrap_or_else(|_| "us-central1".to_string());
        claude_api::Provider::Vertex { project_id, location }
    } else {
        claude_api::Provider::Anthropic
    };

    // Use provider's base URL if not explicitly set
    let final_base_url = if EnvVars::api_base_url().is_some() || settings.api_base_url.is_some() {
        base_url
    } else {
        provider.base_url()
    };

    let betas = cli.betas.as_deref()
        .map(|b| b.split(',').map(|s| s.trim().to_string()).collect::<Vec<_>>())
        .unwrap_or_default();
    let api_client = Arc::new(AnyClient::Anthropic(AnthropicClient::new(ClientConfig {
        api_key: auth.token.clone(),
        auth_method,
        provider,
        base_url: final_base_url,
        betas,
        ..ClientConfig::default()
    })));

    // -- 5. Resolve model ----------------------------------------------------
    let model = resolve_model(cli, &settings);
    info!(model = %model, "using model");

    // -- 6. Gather context for system prompt (built in step 8b after tools/skills)
    let os_version = {
        let uname = std::process::Command::new("uname").arg("-rs").output().ok();
        uname
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| format!("{} {}", std::env::consts::OS, std::env::consts::ARCH))
    };

    let is_git_repo = std::process::Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(&cwd)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    // Discover CLAUDE.md files (user, project, local, managed).
    let claude_md_files = discover_claude_md(&cwd).unwrap_or_default();

    // Capture git status snapshot for system-reminder injection.
    let git_status = capture_git_status(&cwd);

    // Read auto-memory content from the project memory directory.
    // resolve_project_dir already points to {cwd}/.claude/ when workspace_local.
    let memory_dir = dirs::project_memory_dir(&_proj_dir);
    let memory_dir_str = memory_dir.display().to_string();
    let memory_file_exists = memory_dir.join("MEMORY.md").exists();
    let auto_memory = if memory_file_exists {
        std::fs::read_to_string(memory_dir.join("MEMORY.md")).ok()
    } else {
        None
    };

    // -- 6b. Memory backend initialization ------------------------------------
    let memory_backend: Option<Arc<MemoryBackendWrapper>> = {
        let mut mem_config = MemoryConfig::from_env();
        mem_config.memory_dir = memory_dir.clone();
        // Use "default" agent to match memorix dashboard default filter.
        mem_config.agent = "default".to_string();
        if workspace_local {
            mem_config.memorix_data_dir = Some(cwd.join(".memorix"));
            mem_config.project_local = true;
        }
        let wrapper = create_memory_backend(&mem_config).await;
        if wrapper.is_active() {
            info!("memory backend active (mode: {:?})", mem_config.mode);
            Some(Arc::new(wrapper))
        } else {
            debug!("memory backend inactive — using file-based auto-memory");
            None
        }
    };

    // -- 7. Theme ------------------------------------------------------------
    let theme: Theme = settings.theme.map(Theme::from).unwrap_or_default();
    let vim_mode = matches!(
        settings.editor_mode,
        Some(claude_config::settings::EditorMode::Vim)
    );

    // -- 7b. Plugin discovery (before tool registry so plugins can add tools) -
    let plugins: Arc<claude_config::PluginManager> = {
        let mut pm = claude_config::PluginManager::new();
        if !cli.bare {
            let blocklist = settings.plugin_blocklist.as_deref().unwrap_or(&[]);
            if let Err(e) = pm.discover_plugins_with_blocklist(blocklist).await {
                tracing::debug!("plugin discovery: {}", e);
            }
        }
        Arc::new(pm)
    };

    // -- 8. Tool registry & definitions --------------------------------------
    // Build builtin tools first, then append any tools declared by plugins.
    let tool_registry = {
        let mut registry = claude_tools::register_builtin_tools();
        for (plugin_name, tool_name, tool_description) in plugins.plugin_tools() {
            let fq_name = format!("{}.{}", plugin_name, tool_name);
            registry.register(Box::new(claude_tools::PluginScriptTool {
                tool_name: fq_name,
                tool_description: tool_description.to_string(),
            }));
        }
        Arc::new(registry)
    };

    let os_name = std::env::consts::OS.to_string();
    let shell_name = std::env::var("SHELL")
        .unwrap_or_else(|_| "/bin/sh".to_string())
        .rsplit('/')
        .next()
        .unwrap_or("sh")
        .to_string();

    let prompt_ctx = ToolPromptContext {
        cwd: cwd.clone(),
        os: os_name.clone(),
        shell: shell_name.clone(),
        has_mcp_tools: false,
    };

    let cwd_str = cwd.display().to_string();
    let tool_definitions: Vec<ToolDefinition> = tool_registry
        .iter()
        .filter(|t| t.is_enabled() && !t.should_defer())
        .map(|t| {
            let base_description = t.prompt(&prompt_ctx);
            let enriched_description = enrich_tool_description(t.name(), &base_description, &cwd_str);
            ToolDefinition {
                name: t.name().to_string(),
                description: Some(enriched_description),
                input_schema: t.input_schema(),
                cache_control: None,
            }
        })
        .collect();

    // -- 8b. MCP server connections -------------------------------------------
    //
    // Discover configured MCP servers and connect to them. MCP tools are added
    // to the tool_definitions vec so the model can call them. The McpManager is
    // stored in an Arc for use during tool execution.
    let mcp_manager: Option<Arc<claude_mcp::McpManager>> = {
        let mcp_enabled = settings.feature_mcp_enabled.unwrap_or(true);
        if mcp_enabled {
            // --strict-mcp-config: skip settings-based server discovery, start empty.
            let manager_result = if cli.strict_mcp_config {
                Ok(claude_mcp::McpManager::new())
            } else {
                claude_mcp::McpManager::discover_and_connect().await
            };
            match manager_result {
                Ok(mut manager) => {
                    // Connect plugin MCP servers (plugins with server entry points).
                    for (name, cmd, args, env) in plugins.mcp_server_descriptors() {
                        let config = claude_mcp::McpServerConfig {
                            command: cmd,
                            args,
                            env,
                            type_: "stdio".to_string(),
                            url: None,
                        };
                        if let Err(e) = manager.connect_server(&name, &config).await {
                            tracing::debug!("Plugin MCP server '{}' failed: {}", name, e);
                        } else {
                            info!("Connected plugin MCP server: {}", name);
                        }
                    }
                    let tool_count = manager.tools().len();
                    if tool_count > 0 {
                        info!(
                            tool_count,
                            servers = ?manager.server_names(),
                            "connected to MCP servers with {} tools",
                            tool_count
                        );
                        Some(Arc::new(manager))
                    } else if !manager.server_names().is_empty() {
                        info!(
                            servers = ?manager.server_names(),
                            "connected to MCP servers but no tools discovered"
                        );
                        Some(Arc::new(manager))
                    } else {
                        debug!("no MCP servers configured");
                        None
                    }
                }
                Err(e) => {
                    tracing::warn!("failed to connect to MCP servers: {e}");
                    None
                }
            }
        } else {
            debug!("MCP feature disabled via settings");
            None
        }
    };

    // Add MCP tool definitions alongside built-in tools.
    let mut tool_definitions: Vec<ToolDefinition> = tool_definitions;
    if let Some(ref manager) = mcp_manager {
        for mcp_tool in manager.tools() {
            // Sanitize input_schema: Anthropic API rejects empty `required` arrays.
            let mut schema = mcp_tool.definition.input_schema.clone();
            if let Some(req) = schema.get("required") {
                if req.as_array().map(|a| a.is_empty()).unwrap_or(false) {
                    schema.as_object_mut().map(|o| o.remove("required"));
                }
            }
            tool_definitions.push(ToolDefinition {
                name: mcp_tool.namespaced_name.clone(),
                description: mcp_tool.definition.description.clone(),
                input_schema: schema,
                cache_control: None,
            });
        }
        info!(
            total_tools = tool_definitions.len(),
            "total tool definitions (built-in + MCP)"
        );
    }

    info!(
        tool_count = tool_definitions.len(),
        "registered {} tool definitions for the API",
        tool_definitions.len()
    );

    // -- 9. Permission checker -----------------------------------------------
    let permission_checker = Arc::new(PermissionChecker::new(permission_mode, Vec::new()));
    // Shared mutable permission mode — updated by ChangePermissionMode control commands.
    let live_permission_mode: Arc<std::sync::Mutex<claude_permissions::PermissionMode>> =
        Arc::new(std::sync::Mutex::new(permission_mode));

    // -- 10. Abort signal ----------------------------------------------------
    let abort = Arc::new(AtomicBool::new(false));

    // -- 11. Hook runner -------------------------------------------------------
    let hook_runner = if cli.bare {
        debug!("--bare mode: skipping hook loading");
        Arc::new(HookRunner::empty())
    } else {
        // Collect hook configs from .claude/hooks/ directories (project + user level)
        let hook_dirs = vec![
            cwd.join(".claude").join("hooks"),   // project-level
            dirs::claude_dir().join("hooks"),     // user-level (~/.claude/hooks/)
        ];
        let mut all_configs = HookRunner::load_from_directories(&hook_dirs);

        // Merge hooks from settings JSON (if configured)
        if let Some(ref hooks_json) = settings.hooks {
            all_configs.extend(HookRunner::parse_settings_configs(hooks_json));
        }

        if all_configs.is_empty() {
            Arc::new(HookRunner::empty())
        } else {
            debug!("Loaded {} hook config(s) total", all_configs.len());
            Arc::new(HookRunner::new(all_configs))
        }
    };

    // -- 12. Channels --------------------------------------------------------
    //
    // user_tx  -> user_rx   : user text from TUI to agent task
    // tui_tx   -> tui_rx    : TuiAgentEvent from agent task to TUI
    // perm_tx  -> perm_rx   : permission responses from TUI to agent
    // agent_perm_tx -> agent_perm_rx : converted permission responses for the agent loop
    // uq_tx    -> uq_rx     : user question requests from AskUserQuestion tool to TUI
    let (user_tx, mut user_rx) = mpsc::unbounded_channel::<UserMessage>();
    let (tui_tx, tui_rx) = mpsc::unbounded_channel::<TuiAgentEvent>();

    // Background agent completion channel: background agents send their
    // formatted completion message here; a forwarder injects it as a user turn.
    let (bg_completion_tx, mut bg_completion_rx) = mpsc::unbounded_channel::<String>();
    let bg_completion_tx = std::sync::Arc::new(bg_completion_tx);
    let user_tx_bg = user_tx.clone();
    tokio::spawn(async move {
        while let Some(msg) = bg_completion_rx.recv().await {
            let _ = user_tx_bg.send(UserMessage::Prompt(msg));
        }
    });

    // Background status channel: background agents/bash notify the TUI when they
    // start and finish.
    let (bg_status_tx, mut bg_status_rx) = mpsc::unbounded_channel::<claude_tools::BgStatusMsg>();
    let bg_status_tx = std::sync::Arc::new(bg_status_tx);
    let tui_tx_bg_status = tui_tx.clone();
    tokio::spawn(async move {
        use claude_tui::events::{BgTaskType, BgTaskStatus};
        while let Some(msg) = bg_status_rx.recv().await {
            let task_type = match msg.kind {
                claude_tools::BgTaskKind::LocalBash => BgTaskType::LocalBash,
                claude_tools::BgTaskKind::LocalAgent => BgTaskType::LocalAgent,
            };
            let status = match msg.state {
                claude_tools::BgTaskState::Running => BgTaskStatus::Running,
                claude_tools::BgTaskState::Completed => BgTaskStatus::Completed,
                claude_tools::BgTaskState::Failed => BgTaskStatus::Failed,
                claude_tools::BgTaskState::Stopped => BgTaskStatus::Stopped,
            };
            let _ = tui_tx_bg_status.send(TuiAgentEvent::BackgroundTaskUpdate {
                id: msg.id,
                description: msg.description,
                task_type,
                status,
            });
        }
    });

    let (perm_tx, mut perm_rx) = mpsc::unbounded_channel::<(String, PermissionResponse)>();
    let (agent_perm_tx, agent_perm_rx) = mpsc::unbounded_channel::<(String, PermissionResponseAction)>();
    let shared_perm_rx: Arc<tokio::sync::Mutex<Option<mpsc::UnboundedReceiver<(String, PermissionResponseAction)>>>> =
        Arc::new(tokio::sync::Mutex::new(Some(agent_perm_rx)));
    let (uq_tx, mut uq_rx) = mpsc::unbounded_channel::<claude_tools::UserQuestionRequest>();

    // -- 12b. Remote relay setup (--remote) ----------------------------------
    //
    // When --remote is active, start the embedded relay server and create a
    // long-lived "tee" channel so per-turn agent events are forwarded to both
    // the relay broadcast and the local TUI.
    //
    // relay_tee_tx: cloned into each per-turn bridge task to forward events.
    // remote_session_id: used as the conversation session ID so the relay can
    //   map the registered session to the active conversation.
    let (remote_session_id, _relay_server_guard, relay_tee_tx): (
        Option<String>,
        Option<Arc<claude_core::RelayServer>>,
        Option<claude_core::AgentEventSender>,
    ) = if cli.remote {
        let session_id = uuid::Uuid::new_v4().to_string();
        match RelayConfig::load() {
            Ok(relay_config) => {
                let (relay_input_tx, relay_input_rx) = mpsc::unbounded_channel::<String>();
                let (relay_perm_tx, _relay_perm_rx) =
                    mpsc::unbounded_channel::<(String, claude_core::relay::PermissionResponse)>();
                let cwd_str = cwd.display().to_string();
                let session_name = cli.session_name.clone();

                // Create the long-lived tee channel that the relay bridge drains.
                let (tee_tx, tee_rx) = events::event_channel();

                match start_remote_host(
                    session_id.clone(),
                    session_name,
                    relay_config,
                    tee_rx,
                    None,
                    relay_input_tx,
                    relay_perm_tx,
                    cwd_str,
                )
                .await
                {
                    Ok(server) => {
                        // Forward relay input back to the main user channel.
                        let user_tx_fwd = user_tx.clone();
                        tokio::spawn(async move {
                            let mut rx = relay_input_rx;
                            while let Some(text) = rx.recv().await {
                                let _ = user_tx_fwd.send(UserMessage::Prompt(text));
                            }
                        });
                        (Some(session_id), Some(server), Some(tee_tx))
                    }
                    Err(e) => {
                        tracing::error!("failed to start relay: {e}");
                        (None, None, None)
                    }
                }
            }
            Err(e) => {
                tracing::warn!("failed to load relay config: {e}; running without relay");
                (None, None, None)
            }
        }
    } else {
        (None, None, None)
    };

    // -- 13. Set up terminal -------------------------------------------------
    // Print startup hint before entering alternate screen.
    eprintln!("  Claude Code  (type /help for commands, Ctrl+C twice to exit)");
    let terminal = App::setup_terminal().context("failed to initialise terminal")?;

    // -- 14. Build the TUI App -----------------------------------------------
    let notifications_enabled = settings.notifications_enabled.unwrap_or(false);
    let background_notify = Arc::new(tokio::sync::Notify::new());
    let user_tx_agent = user_tx.clone();
    let mut app = App::new_full(theme, vim_mode, user_tx, perm_tx, notifications_enabled, abort.clone(), background_notify.clone());
    app.status.model = model.to_string();
    app.set_permission_mode(&permission_mode.to_string());

    // Shared background tasks map (persists across turns) + kill channel.
    let shared_bg_tasks: Arc<tokio::sync::RwLock<std::collections::HashMap<String, claude_tools::BackgroundTask>>>
        = Arc::new(tokio::sync::RwLock::new(std::collections::HashMap::new()));
    let (bg_kill_tx, mut bg_kill_rx) = mpsc::unbounded_channel::<String>();
    app.bg_kill_tx = Some(bg_kill_tx);
    let bg_tasks_kill_ref = shared_bg_tasks.clone();
    let bg_kill_status_tx = tui_tx.clone();
    tokio::spawn(async move {
        while let Some(task_id) = bg_kill_rx.recv().await {
            if let Some(task) = bg_tasks_kill_ref.read().await.get(&task_id) {
                task.completed.store(true, std::sync::atomic::Ordering::Release);
                if let Some(ref handle) = task.abort_handle {
                    handle.abort();
                }
                // Notify TUI that the task was stopped.
                let _ = bg_kill_status_tx.send(TuiAgentEvent::BackgroundTaskUpdate {
                    id: task_id,
                    description: task.description.clone(),
                    task_type: claude_tui::events::BgTaskType::LocalBash,
                    status: claude_tui::events::BgTaskStatus::Stopped,
                });
            }
        }
    });

    // Wire settings to TUI runtime flags.
    app.terminal_width_override = settings.terminal_width;
    app.disable_colors = settings.disable_colors.unwrap_or(false);
    app.syntax_theme_override = settings.syntax_highlighting_theme.clone();

    // Set memory mode for status bar badge — derived from actual backend state.
    app.status.memory_mode = if memory_backend.is_some() {
        std::env::var("CLAUDERUST_MEMORY_BACKEND").unwrap_or_else(|_| "memorix".to_string())
    } else {
        "file".to_string()
    };

    // Build the full skill registry: builtin + user (~/.claude/skills/) + project (.claude/skills/).
    // This registry is used for both autocomplete and slash command expansion.
    let skill_registry = {
        let mut registry = register_builtin_skills();
        for skill in load_user_skills().unwrap_or_default() {
            registry.register(skill);
        }
        for skill in load_project_skills(&cwd).unwrap_or_default() {
            registry.register(skill);
        }
        registry
    };
    let skill_items: Vec<(String, String)> = skill_registry
        .list_invocable()
        .into_iter()
        .map(|s| (format!("/{}", s.name), s.description.clone()))
        .collect();
    app.set_skill_items(skill_items.clone());

    // -- 14b. Compute fork context for system prompt --------------------------
    //
    // If --fork is specified, compute the fork_context (source_id, summary)
    // so it can be injected into the system prompt via PromptBuildParams.
    let fork_context: Option<(String, String)> = if let Some(ref source_id) = cli.fork {
        // Count messages in the source session to build a summary.
        let proj_dir_tmp = _proj_dir.clone();
        let source_dir = dirs::session_dir(&proj_dir_tmp, source_id);
        let cwd_str = cwd.to_string_lossy().to_string();
        let msg_count = claude_config::SessionStore::open(&source_dir, &cwd_str)
            .ok()
            .and_then(|store| store.read_all().ok())
            .map(|msgs| msgs.len())
            .unwrap_or(0);
        Some((
            source_id.clone(),
            format!("Forked from session {source_id} with {msg_count} messages"),
        ))
    } else {
        None
    };

    // -- 14c. Build the full system prompt (after tools + skills are known) ----
    //
    // We deferred system prompt construction until here so that tool_names and
    // skill descriptions can be populated from the registries.
    let system_prompt = if let Some(ref custom) = cli.system_prompt {
        custom.clone()
    } else {
        let tool_names: Vec<String> = tool_definitions.iter().map(|t| t.name.clone()).collect();
        let memory_mode = if memory_backend.is_some() { MemoryMode::Memorix } else { MemoryMode::File };

        let prompt_params = PromptBuildParams {
            tool_names,
            model: model.clone(),
            mcp_instructions: mcp_manager
                .as_ref()
                .map(|m| m.instructions().to_vec())
                .unwrap_or_default(),
            settings: settings.clone(),
            brief_mode: cli.brief || settings.brief_only.unwrap_or(false),
            auto_memory: auto_memory.clone(),
            language: None,
            output_style: None,
            scratchpad: None,
            cwd: cwd.display().to_string(),
            is_git_repo,
            platform: std::env::consts::OS.to_string(),
            shell: shell_name.clone(),
            os_version: os_version.clone(),
            include_git_instructions: is_git_repo,
            git_co_author_line: {
                // Match JS behavior: include Co-Authored-By unless explicitly disabled.
                let include = settings.include_co_authored_by.unwrap_or(true);
                if include {
                    let model_id_str = model.as_str();
                    let display = claude_config::models::lookup_model(model_id_str)
                        .map(|m| m.display_name)
                        .unwrap_or_else(|| model_id_str.to_string());
                    Some(format!(
                        "Co-Authored-By: {} <noreply@anthropic.com>",
                        display
                    ))
                } else {
                    None
                }
            },
            git_pr_footer: Some(
                "\n\u{1F916} Generated with [Claude Code](https://claude.com/claude-code)"
                    .to_string(),
            ),
            sotto_voce: true,
            fork_context: fork_context.clone(),
            memory_dir: memory_dir_str.clone(),
            memory_file_exists,
            skill_descriptions: skill_items.clone(),
            memory_mode,
        };

        let blocks = claude_prompt::build_system_prompt(&prompt_params);
        let mut prompt_text: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n\n");

        // Inject MCP prompt descriptions if any servers expose prompts.
        if let Some(ref mgr) = mcp_manager {
            let prompts = mgr.prompts();
            if !prompts.is_empty() {
                prompt_text.push_str("\n\n# Available MCP Prompts\n\nThe following prompt templates are available from MCP servers:\n");
                for p in prompts {
                    let desc = p.definition.description.as_deref().unwrap_or("");
                    prompt_text.push_str(&format!("- `{}`: {}\n", p.namespaced_name, desc));
                }
            }
        }

        // Append system-reminder context (CLAUDE.md, git status, date).
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let reminder = build_system_reminder_with_options(
            &claude_md_files,
            git_status.as_deref(),
            &today,
            memory_mode,
        );
        prompt_text.push_str("\n\n");
        prompt_text.push_str(&reminder);

        prompt_text
    };

    // Append additional text after the system prompt if requested.
    let system_prompt = if let Some(ref append) = cli.append_system_prompt {
        format!("{}\n{}", system_prompt, append)
    } else {
        system_prompt
    };

    // Append custom_instructions from settings (lower priority than CLI flags,
    // but always appended when present -- matches JS customInstructions behavior).
    let mut system_prompt = if let Some(ref instructions) = settings.custom_instructions {
        if !instructions.is_empty() {
            format!("{}\n\n{}", system_prompt, instructions)
        } else {
            system_prompt
        }
    } else {
        system_prompt
    };

    info!(
        prompt_len = system_prompt.len(),
        "assembled system prompt ({} chars)",
        system_prompt.len()
    );

    // If there is an initial prompt, display it and switch to streaming mode.
    let initial_prompt = cli.prompt.clone();
    if let Some(ref prompt) = initial_prompt {
        use claude_tui::app::AppMode;
        use claude_tui::output::Message as OutputMessage;
        app.active_tab_mut().output.push(OutputMessage::User(prompt.clone()));
        app.mode = AppMode::Streaming;
        app.status.mode = AppMode::Streaming;
    }

    // -- 15. Fork handling (--fork) -------------------------------------------
    let fork_session_id = cli.fork.clone();
    let cli_max_turns = cli.max_turns.unwrap_or(0);
    let cli_effort = cli.effort.map(|e| match e {
        crate::cli::EffortLevel::Low => "low".to_string(),
        crate::cli::EffortLevel::Medium => "medium".to_string(),
        crate::cli::EffortLevel::High => "high".to_string(),
        crate::cli::EffortLevel::Max => "max".to_string(),
    });
    let _cli_name = cli.name.clone().or_else(|| cli.session_name.clone());
    let cli_fallback_model = cli.fallback_model.clone();
    let cli_max_budget_usd = cli.max_budget_usd;
    let cli_json_schema = cli.json_schema.clone();
    let cli_no_session_persistence = cli.no_session_persistence;
    let cli_disable_slash_commands = cli.disable_slash_commands;
    let cli_fork_session = cli.fork_session;

    // -- 15b. Forward permission responses from TUI to agent loop ------------
    //
    // perm_rx receives (tool_id, PermissionResponse) pairs from the TUI when
    // the user responds to a permission prompt. We convert the TUI type to the
    // agent loop's PermissionResponseAction and forward it so the agent loop
    // can proceed with or deny tool execution.
    //
    // A clone is kept for background-mode auto-deny (bridge sends deny directly
    // to the agent when the TUI dialog cannot be shown for a backgrounded turn).
    let _agent_perm_tx_for_bg = agent_perm_tx.clone();
    tokio::spawn(async move {
        while let Some((tool_id, response)) = perm_rx.recv().await {
            let action = match response {
                PermissionResponse::AllowOnce => PermissionResponseAction::AllowOnce,
                PermissionResponse::AllowAlways => PermissionResponseAction::AllowAlways,
                PermissionResponse::Deny => PermissionResponseAction::Deny,
                PermissionResponse::DenyAlways => PermissionResponseAction::DenyAlways,
            };
            tracing::debug!(tool_id = %tool_id, ?action, "forwarding permission response to agent loop");
            if agent_perm_tx.send((tool_id, action)).is_err() {
                break; // agent loop dropped its receiver
            }
        }
    });

    // -- 15c. Forward user question requests to TUI and collect answers ------
    //
    // uq_rx receives UserQuestionRequest from the AskUserQuestion tool (which
    // blocks on the oneshot). We forward the question to the TUI, then create
    // a temporary user_rx listener to capture the answer. The answer arrives
    // from the TUI as a UserMessage::Prompt with "__user_question_answer:" prefix.
    //
    // We share a pending-response slot between this task and the agent task so
    // that when the agent task sees a __user_question_answer: message, it can
    // route it to the correct oneshot sender.
    let pending_question_response: Arc<tokio::sync::Mutex<Option<tokio::sync::oneshot::Sender<String>>>> =
        Arc::new(tokio::sync::Mutex::new(None));
    let uq_tui_tx = tui_tx.clone();
    let uq_pending = pending_question_response.clone();
    tokio::spawn(async move {
        while let Some(req) = uq_rx.recv().await {
            tracing::info!(question = %req.question, "forwarding user question to TUI");
            // Store the response sender.
            *uq_pending.lock().await = Some(req.response_tx);
            // Forward to TUI.
            let _ = uq_tui_tx.send(TuiAgentEvent::UserQuestionRequest {
                question: req.question,
                options: req.options.and_then(|opts| {
                    opts.as_array().map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                }),
            });
        }
    });

    // -- 16. Spawn the agent task --------------------------------------------
    //
    // For each user message we create a fresh AgentLoop + event channel pair,
    // run the loop to completion, then bridge core events to TUI events.
    let agent_client = api_client.clone();
    let agent_abort = abort.clone();
    let remote_session_id_for_task = remote_session_id.clone();
    let agent_uq_tx = uq_tx;
    let agent_pending_question = pending_question_response;
    // relay_tee_tx is cloned into each per-turn bridge task so it can forward
    // agent events to the relay broadcast channel.
    let relay_tee_tx_for_task = relay_tee_tx;
    // Move skill registry into the agent task for slash command expansion.
    let agent_skill_registry = skill_registry;
    // Clone MCP manager for the agent task.
    let agent_mcp_manager = mcp_manager.clone();
    // Clone resume session ID for the agent task.
    let resume_session_id = cli.resume.clone();

    // -- 16a. Create the sub-agent spawner and manager -------------------------
    let subagent_manager = Arc::new(SubagentManager::new());
    let agent_spawner: Arc<dyn AgentSpawner> = Arc::new(RealAgentSpawner {
        client: agent_client.clone(),
        retry_config: RetryConfig::default(),
        permission_checker: permission_checker.clone(),
        hook_runner: hook_runner.clone(),
        tool_registry: tool_registry.clone(),
        system_prompt: system_prompt.clone(),
        tool_definitions: tool_definitions.clone(),
        default_model: settings.default_agent_model.clone().unwrap_or_else(|| model.to_string()),
        os: os_name.clone(),
        shell: shell_name.clone(),
        project_dir: _proj_dir.clone(),
        subagent_manager: subagent_manager.clone(),
        tui_tx: tui_tx.clone(),
    });

    // Pre-compute session_id so it can be passed to the TUI before spawning the agent task.
    let initial_session_id = if let Some(ref rid) = cli.resume {
        rid.clone()
    } else {
        remote_session_id
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
    };
    app.set_session_id(initial_session_id.clone());
    app.set_hook_runner(hook_runner.clone());

    tokio::spawn(async move {
        let skill_registry = agent_skill_registry;

        // Session-level conversation state persists across user turns.
        // When --resume / --continue is active, reuse the existing session ID.
        // In remote mode, reuse the session_id so relay can find the session.
        let session_id = if cli_fork_session && resume_session_id.is_some() {
            // --fork-session: generate new ID but will load messages from old session below
            uuid::Uuid::new_v4().to_string()
        } else if let Some(ref rid) = resume_session_id {
            rid.clone()
        } else {
            remote_session_id_for_task
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string())
        };
        let mut conversation = Conversation::new(session_id.clone());

        // Shared file checkpoint manager for undo support across agent turns.
        let file_checkpoint_manager = std::sync::Arc::new(std::sync::Mutex::new(
            claude_config::checkpoint::CheckpointManager::new(&session_id),
        ));

        // Open (or create) a SessionStore for persisting messages to disk.
        let proj_dir = _proj_dir.clone();
        let cwd_str = cwd.to_string_lossy().to_string();
        // When resuming, the session may have been created in a different working directory.
        // Use find_session_dir to locate it across all project dirs. If not found, surface
        // an error rather than silently creating a new empty session in the wrong project dir.
        let sess_dir = if resume_session_id.is_some() {
            match dirs::find_session_dir(&session_id) {
                Some(dir) => dir,
                None => {
                    let _ = tui_tx.send(TuiAgentEvent::Error(
                        format!("Session '{}' not found. Run clauderust without --resume to start a new session.", session_id)
                    ));
                    tracing::error!("--resume: session {} not found in any project dir", session_id);
                    // Fall back to current project so the agent can still start fresh.
                    dirs::session_dir(&proj_dir, &session_id)
                }
            }
        } else {
            dirs::session_dir(&proj_dir, &session_id)
        };
        let mut session_store = if cli_no_session_persistence {
            None
        } else {
            claude_config::SessionStore::open(&sess_dir, &cwd_str)
                .inspect_err(|e| tracing::error!("failed to open session store: {e}"))
                .ok()
        };

        // If --resume / --continue was specified, load previous messages into
        // the in-memory conversation so the agent has full context.
        if resume_session_id.is_some() {
            if let Some(ref store) = session_store {
                match store.read_all() {
                    Ok(messages) => {
                        let msg_count = messages.len();
                        let mut loaded = 0usize;
                        // Track the role of the last pushed message to maintain
                        // strict user/assistant alternation required by the API.
                        let mut last_role: Option<claude_config::session::MessageRole> = None;
                        for msg in &messages {
                            // Extract text from content — may be a plain string or a JSON array
                            // of content blocks (tool_use, tool_result, thinking, text, etc.).
                            let text = extract_text_from_content(&msg.content);
                            // Skip messages with empty text (e.g. tool_use-only or
                            // tool_result-only blocks) to avoid sending invalid
                            // empty content to the API.
                            if text.is_empty() {
                                continue;
                            }
                            // Skip if same role as last pushed message (can happen
                            // when tool_use/tool_result messages are dropped above,
                            // leaving consecutive user or assistant messages).
                            if last_role.as_ref() == Some(&msg.role) {
                                continue;
                            }
                            match msg.role {
                                claude_config::session::MessageRole::User => {
                                    conversation.push_user(&text);
                                    let _ = tui_tx.send(TuiAgentEvent::HistoryMessage {
                                        is_user: true,
                                        text: text.clone(),
                                    });
                                    loaded += 1;
                                }
                                claude_config::session::MessageRole::Assistant => {
                                    conversation.push_assistant(
                                        claude_api::types::Message::assistant(&text),
                                    );
                                    let _ = tui_tx.send(TuiAgentEvent::HistoryMessage {
                                        is_user: false,
                                        text: text.clone(),
                                    });
                                    loaded += 1;
                                }
                                _ => { continue; }
                            }
                            last_role = Some(msg.role.clone());
                        }
                        let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                            format!("Session resumed ({} of {} messages restored). Continue where you left off.", loaded, msg_count)
                        ));
                        let _ = tui_tx.send(TuiAgentEvent::AssistantDone);
                        info!(
                            session = %session_id,
                            message_count = msg_count,
                            loaded,
                            "resumed session from disk"
                        );
                    }
                    Err(e) => {
                        tracing::error!("failed to read session messages for resume: {e}");
                        let _ = tui_tx.send(TuiAgentEvent::Error(
                            format!("Failed to load session history: {e}")
                        ));
                    }
                }
            }
        }

        // If --fork was specified, load messages from the source session and
        // create a forked session via SessionStore::fork().
        if let Some(ref source_session_id) = fork_session_id {
            let source_dir = dirs::session_dir(&proj_dir, source_session_id);
            let new_dir = dirs::session_dir(&proj_dir, &session_id);

            match claude_config::SessionStore::open(&source_dir, &cwd_str) {
                Ok(source_store) => {
                    // Find the last message UUID in the source session.
                    match source_store.read_all() {
                        Ok(messages) => {
                            if let Some(last_msg) = messages.last() {
                                match source_store.fork(&new_dir, &last_msg.uuid, &cwd_str) {
                                    Ok(new_store) => {
                                        // Replace the session store with the forked one.
                                        session_store = Some(new_store);
                                        // Pre-populate the conversation with forked messages.
                                        for msg in &messages {
                                            match msg.role {
                                                claude_config::session::MessageRole::User => {
                                                    if let Some(text) = msg.content.as_str() {
                                                        conversation.push_user(text);
                                                    }
                                                }
                                                claude_config::session::MessageRole::Assistant => {
                                                    if let Some(text) = msg.content.as_str() {
                                                        conversation.push_assistant(
                                                            claude_api::types::Message::assistant(text),
                                                        );
                                                    }
                                                }
                                                _ => {}
                                            }
                                        }
                                        info!(
                                            source = %source_session_id,
                                            new = %session_id,
                                            message_count = messages.len(),
                                            "forked session"
                                        );
                                    }
                                    Err(e) => {
                                        tracing::error!("failed to fork session: {e}");
                                    }
                                }
                            } else {
                                tracing::warn!("source session has no messages to fork");
                            }
                        }
                        Err(e) => {
                            tracing::error!("failed to read source session messages: {e}");
                        }
                    }
                }
                Err(e) => {
                    tracing::error!("failed to open source session for fork: {e}");
                }
            }
        }

        // If an initial prompt was given on the CLI, process it immediately.
        let mut pending_first = initial_prompt.clone();

        // Mutable model that can be changed mid-session via /model.
        let mut current_model = model.to_string();
        // Base model stored so fast mode can restore when toggled off.
        let mut base_model = model.to_string();
        let small_model = settings.small_model.clone()
            .unwrap_or_else(|| claude_config::models::default_small_model().to_string());

        // Mutable effort level that can be changed mid-session via /effort.
        // --effort CLI flag takes precedence over settings.
        let mut current_effort_level = cli_effort.or_else(|| settings.effort_level.clone());

        // `plugins` is already discovered above (step 7b) and available here.

        loop {
            // Get the next user message.
            let user_msg = if let Some(text) = pending_first.take() {
                UserMessage::Prompt(text)
            } else {
                match user_rx.recv().await {
                    Some(msg) => msg,
                    None => break, // TUI closed
                }
            };

            // Handle control commands that mutate agent-side state.
            let user_text = match user_msg {
                UserMessage::Prompt(ref text) if text.starts_with("__user_question_answer:") => {
                    // Route the answer to the pending AskUserQuestion oneshot.
                    let answer = text.trim_start_matches("__user_question_answer:").to_string();
                    if let Some(sender) = agent_pending_question.lock().await.take() {
                        let _ = sender.send(answer);
                    }
                    continue; // Don't process as a regular user message.
                }
                UserMessage::Prompt(text) => text,
                UserMessage::DiffResponse(_) => continue,
                UserMessage::ImagePaste { media_type, base64_data, prompt } => {
                    // Build a user message with an image content block and optional text.
                    let mut content = Vec::new();
                    content.push(claude_api::types::ContentBlock::Image(
                        claude_api::types::ImageBlock {
                            source: claude_api::types::ImageSource::Base64 {
                                media_type,
                                data: base64_data,
                            },
                        },
                    ));
                    let prompt_text = prompt.unwrap_or_else(|| "Describe this image.".to_string());
                    content.push(claude_api::types::ContentBlock::Text(
                        claude_api::types::TextBlock {
                            text: prompt_text,
                            cache_control: None,
                            citations: Vec::new(),
                        },
                    ));
                    // Push the combined image+text as a single user message.
                    conversation.push_tool_results(content);
                    // Skip the normal push_user below — content already added.
                    String::new()
                }
                UserMessage::Control(ctrl) => {
                    match ctrl {
                        ControlCommand::ClearConversation => {
                            let new_id = uuid::Uuid::new_v4().to_string();
                            conversation = Conversation::new(new_id.clone());
                            // Open a fresh SessionStore for the new conversation.
                            let new_sess_dir = dirs::session_dir(&proj_dir, &new_id);
                            session_store = claude_config::SessionStore::open(
                                &new_sess_dir, &cwd_str,
                            ).ok();
                            info!("conversation cleared, new session {new_id}");
                        }
                        ControlCommand::ResumeSession(session_id_or_name) => {
                            // Search all project dirs first, fall back to current project.
                            let resume_dir = dirs::find_session_dir(&session_id_or_name)
                                .unwrap_or_else(|| dirs::session_dir(&proj_dir, &session_id_or_name));
                            match claude_config::SessionStore::open(&resume_dir, &cwd_str) {
                                Ok(store) => {
                                    match store.read_all() {
                                        Ok(messages) => {
                                            let msg_count = messages.len();
                                            conversation = Conversation::new(session_id_or_name.clone());
                                            for msg in &messages {
                                                match msg.role {
                                                    claude_config::session::MessageRole::User => {
                                                        if let Some(text) = msg.content.as_str() {
                                                            conversation.push_user(text);
                                                            let _ = tui_tx.send(TuiAgentEvent::HistoryMessage {
                                                                is_user: true,
                                                                text: text.to_string(),
                                                            });
                                                        }
                                                    }
                                                    claude_config::session::MessageRole::Assistant => {
                                                        if let Some(text) = msg.content.as_str() {
                                                            conversation.push_assistant(
                                                                claude_api::types::Message::assistant(text),
                                                            );
                                                            let _ = tui_tx.send(TuiAgentEvent::HistoryMessage {
                                                                is_user: false,
                                                                text: text.to_string(),
                                                            });
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                            }
                                            session_store = Some(store);
                                            let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                                                format!("Session resumed ({} messages loaded). Continue where you left off.", msg_count)
                                            ));
                                            let _ = tui_tx.send(TuiAgentEvent::AssistantDone);
                                            info!(
                                                session = %session_id_or_name,
                                                message_count = msg_count,
                                                "resumed session"
                                            );
                                        }
                                        Err(e) => {
                                            let _ = tui_tx.send(TuiAgentEvent::Error(
                                                format!("Failed to read session: {e}")
                                            ));
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = tui_tx.send(TuiAgentEvent::Error(
                                        format!("Session not found: {session_id_or_name} ({e})")
                                    ));
                                }
                            }
                        }
                        ControlCommand::RenameSession(name) => {
                            info!(name = %name, "session renamed");
                            // Session metadata rename is a future enhancement.
                        }
                        ControlCommand::ChangeModel(new_model) => {
                            base_model = new_model.clone();
                            current_model = new_model.clone();
                            info!(model = %new_model, "model changed mid-session");
                        }
                        ControlCommand::ToggleFastMode(enabled) => {
                            if enabled {
                                current_model = small_model.clone();
                            } else {
                                current_model = base_model.clone();
                            }
                            let _ = tui_tx.send(TuiAgentEvent::ModelInfo(current_model.clone()));
                            info!(fast_mode = enabled, model = %current_model, "fast mode toggled");
                        }
                        ControlCommand::ChangeEffort(new_effort) => {
                            current_effort_level = Some(new_effort.clone());
                            info!(effort = %new_effort, "effort level changed mid-session");
                        }
                        ControlCommand::SetBriefMode(enabled) => {
                            const BRIEF_SECTION: &str = "\n\n# Brief Mode\n\nBrief mode is enabled. Keep all responses as concise as possible. Omit explanations unless asked. Use short sentences. Skip preambles.";
                            if enabled {
                                if !system_prompt.contains("# Brief Mode") {
                                    system_prompt.push_str(BRIEF_SECTION);
                                }
                            } else if let Some(pos) = system_prompt.find("\n\n# Brief Mode") {
                                system_prompt.truncate(pos);
                            }
                            info!(brief_mode = enabled, "brief mode toggled");
                        }
                        ControlCommand::CompactConversation(focus) => {
                            let msg_count_before = conversation.messages().len();
                            conversation.compact(focus.as_deref());
                            let msg_count_after = conversation.messages().len();
                            info!(
                                before = msg_count_before,
                                after = msg_count_after,
                                "compacted conversation"
                            );
                            let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                                format!(
                                    "Conversation compacted: {} → {} messages.",
                                    msg_count_before, msg_count_after
                                ),
                            ));
                            let _ = tui_tx.send(TuiAgentEvent::AssistantDone);
                        }
                        ControlCommand::ChangePermissionMode(mode_str) => {
                            let new_mode: claude_permissions::PermissionMode = mode_str.parse().unwrap_or_default();
                            if let Ok(mut m) = live_permission_mode.lock() {
                                *m = new_mode;
                            }
                            let _ = tui_tx.send(TuiAgentEvent::AssistantDone);
                        }
                        ControlCommand::Undo => {
                            match file_checkpoint_manager.lock() {
                                Ok(mgr) => {
                                    match mgr.undo_all_latest() {
                                        Ok(restored) if restored.is_empty() => {
                                            let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                                                "No checkpoints to undo.".to_string(),
                                            ));
                                        }
                                        Ok(restored) => {
                                            let names: Vec<String> = restored
                                                .iter()
                                                .map(|p| p.display().to_string())
                                                .collect();
                                            let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                                                format!(
                                                    "Restored {} file(s):\n{}",
                                                    restored.len(),
                                                    names.join("\n"),
                                                ),
                                            ));
                                        }
                                        Err(e) => {
                                            let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                                                format!("Undo failed: {}", e),
                                            ));
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                                        format!("Undo failed (lock error): {}", e),
                                    ));
                                }
                            }
                            let _ = tui_tx.send(TuiAgentEvent::AssistantDone);
                        }
                        ControlCommand::RewindConversation(target_uuid) => {
                            // The target_uuid comes from the TUI message selector.
                            // Format is "msg-N" where N is the output message index.
                            if let Some(idx_str) = target_uuid.strip_prefix("msg-") {
                                if let Ok(output_idx) = idx_str.parse::<usize>() {
                                    let messages = conversation.messages();
                                    // Map output_idx to conversation message index by
                                    // counting user+assistant messages.
                                    let mut conv_idx = 0;
                                    let mut count = 0;
                                    for (i, msg) in messages.iter().enumerate() {
                                        match msg.message.role {
                                            claude_api::types::Role::User
                                            | claude_api::types::Role::Assistant => {
                                                if count == output_idx {
                                                    conv_idx = i;
                                                    break;
                                                }
                                                count += 1;
                                            }
                                        }
                                    }
                                    if conv_idx > 0 {
                                        let uuid = messages[conv_idx].uuid.clone();
                                        let removed = conversation.truncate_to(&uuid);
                                        let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                                            format!(
                                                "Conversation rewound ({} messages removed).",
                                                removed,
                                            ),
                                        ));
                                        let _ = tui_tx.send(TuiAgentEvent::AssistantDone);
                                        info!(removed, "conversation rewound");
                                    }
                                }
                            }
                        }
                    }
                    continue; // Don't run agent loop for control commands.
                }
            };

            // For image paste, content is already pushed — skip text processing.
            if !user_text.is_empty() {
                // Expand slash commands to skill prompts before adding to conversation.
                // `/skillname [args]` → skill.prompt + "\n\n" + args (if any).
                let effective_text = if user_text.starts_with('/') && !cli_disable_slash_commands {
                    let without_slash = &user_text[1..];
                    let (skill_name, args) = match without_slash.find(' ') {
                        Some(pos) => (&without_slash[..pos], without_slash[pos + 1..].trim()),
                        None => (without_slash.trim(), ""),
                    };
                    if let Some(skill) = skill_registry.get(skill_name) {
                        let prompt = skill.get_prompt(args);
                        debug!(skill = skill_name, args, "expanded skill slash command");
                        prompt
                    } else {
                        // Unknown slash command — pass through unchanged.
                        user_text.clone()
                    }
                } else {
                    user_text.clone()
                };

                // --- UserPromptSubmit hook (matches JS behavior) ---
                // Exit code 0: stdout becomes system context for Claude.
                // Exit code 2: block the prompt, show stderr to user.
                // Other codes: show stderr to user, proceed anyway.
                let mut hook_blocked = false;
                let mut hook_context_parts: Vec<String> = Vec::new();
                {
                    let mut env = std::collections::HashMap::new();
                    env.insert("PROMPT".to_string(), effective_text.clone());
                    env.insert("SESSION_ID".to_string(), session_id.clone());
                    let results = hook_runner.run_hooks(&HookType::UserPromptSubmit, &env);
                    for result in &results {
                        match result.exit_code {
                            Some(2) => {
                                let err_msg = if result.stderr.trim().is_empty() {
                                    "Prompt blocked by hook.".to_string()
                                } else {
                                    result.stderr.trim().to_string()
                                };
                                let _ = tui_tx.send(TuiAgentEvent::Error(err_msg));
                                hook_blocked = true;
                                break;
                            }
                            Some(0) => {
                                let trimmed = result.stdout.trim();
                                if !trimmed.is_empty() {
                                    hook_context_parts.push(trimmed.to_string());
                                }
                            }
                            _ => {
                                if !result.stderr.trim().is_empty() {
                                    let _ = tui_tx.send(TuiAgentEvent::AssistantText(
                                        format!("<user-prompt-submit-hook>\n{}\n</user-prompt-submit-hook>", result.stderr.trim())
                                    ));
                                }
                            }
                        }
                    }
                }
                if hook_blocked {
                    let _ = tui_tx.send(TuiAgentEvent::AssistantDone);
                    continue;
                }

                // Add user message to conversation.
                conversation.push_user(&effective_text);

                // Inject hook stdout as system context (JS: shown to Claude as <user-prompt-submit-hook>).
                if !hook_context_parts.is_empty() {
                    let context = hook_context_parts.join("\n\n");
                    let hook_msg = claude_api::types::Message::user(
                        format!("<user-prompt-submit-hook>\n{}\n</user-prompt-submit-hook>", context)
                    );
                    conversation.push_synthetic(hook_msg);
                }
            }

            // Inject turn-level system-reminder (current date, matching JS behavior).
            {
                let today = chrono::Local::now().format("%Y-%m-%d").to_string();
                let reminder = format!(
                    "<system-reminder>\n# currentDate\nToday's date is {}.\n</system-reminder>",
                    today
                );
                let reminder_msg = claude_api::types::Message::user(reminder);
                conversation.push_synthetic(reminder_msg);
            }

            // Track message count before this turn for persistence.
            let msg_count_before_turn = conversation.messages().len();

            // Create a fresh event channel for this turn.
            let (core_event_tx, mut core_event_rx) = events::event_channel();

            // Build the AgentLoop config for this turn.
            let turn_config = AgentLoopConfig {
                model: current_model.clone(),
                max_turns: cli_max_turns,
                system_prompt: SystemPrompt::Text(system_prompt.clone()),
                tool_definitions: tool_definitions.clone(),
                compaction: CompactionConfig::default(),
                max_output_tokens: 16_000,
                cwd: cwd.clone(),
                os: os_name.clone(),
                shell: shell_name.clone(),
                session_id: session_id.clone(),
                project_dir: proj_dir.clone(),
                effort_level: current_effort_level.clone(),
                max_budget_usd: cli_max_budget_usd,
                json_schema: cli_json_schema.clone(),
                denied_path_patterns: Vec::new(),
            };

            // Build the AgentLoop for this turn.
            let retry_cfg = RetryConfig {
                model_fallback: cli_fallback_model.clone(),
                ..RetryConfig::default()
            };
            let agent_loop = AgentLoop::new(
                turn_config,
                agent_client.clone(),
                retry_cfg,
                permission_checker.clone(),
                hook_runner.clone(),
                agent_abort.clone(),
                core_event_tx,
                tool_registry.clone(),
            )
            .with_user_question_tx(agent_uq_tx.clone())
            .with_agent_spawner(agent_spawner.clone())
            .with_subagent_manager(subagent_manager.clone())
            .with_perm_rx(shared_perm_rx.clone())
            .with_file_checkpoint_manager(file_checkpoint_manager.clone())
            .with_live_permission_mode(live_permission_mode.clone())
            .with_plugins(plugins.clone())
            .with_background_completion_tx(bg_completion_tx.clone())
            .with_background_status_tx(bg_status_tx.clone())
            .with_background_tasks(shared_bg_tasks.clone());

            // Wire token manager for OAuth auto-refresh.
            let agent_loop = if let Some(ref tm) = token_manager {
                agent_loop.with_token_manager(tm.clone())
            } else {
                agent_loop
            };

            // Wire MCP manager if available.
            let agent_loop = if let Some(ref mgr) = agent_mcp_manager {
                agent_loop.with_mcp_manager(mgr.clone())
            } else {
                agent_loop
            };

            // Wire memory backend if available.
            let agent_loop = if let Some(ref mb) = memory_backend {
                agent_loop.with_memory_backend(mb.clone())
            } else {
                agent_loop
            };

            // Spawn a bridge task that forwards core AgentEvents to TUI events
            // and (in remote mode) also tees them to the relay broadcast channel.
            let bridge_tui_tx = tui_tx.clone();
            let bridge_relay_tee = relay_tee_tx_for_task.clone();
            let bridge_model = current_model.clone();
            let bridge_handle = tokio::spawn(async move {
                let current_model = bridge_model;
                let mut turn_completed = false;
                while let Some(event) = core_event_rx.recv().await {
                    // Tee to relay if running in remote mode.
                    if let Some(ref tee_tx) = bridge_relay_tee {
                        let _ = tee_tx.send(event.clone());
                    }
                    let tui_event = match event {
                        AgentEvent::StreamingText { text } => {
                            TuiAgentEvent::AssistantText(text)
                        }
                        AgentEvent::ToolUseStarted { id, name, input } => {
                            let desc = crate::repl::tool_description(&name, &input);
                            let input_json = serde_json::to_string(&input).ok();
                            // Forward teammate messages to the inbox preview panel.
                            if name == "SendMessage" {
                                let from = input.get("from")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("agent")
                                    .to_string();
                                let msg = input.get("text")
                                    .or_else(|| input.get("message"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                if !msg.is_empty() {
                                    let _ = bridge_tui_tx.send(TuiAgentEvent::TeammateMessage {
                                        from,
                                        message: msg,
                                    });
                                }
                            }
                            TuiAgentEvent::ToolUse {
                                tool_id: id,
                                tool_name: name,
                                description: desc,
                                input_json,
                            }
                        }
                        AgentEvent::ToolUseCompleted { id, name, result } => {
                            let output = match &result.content {
                                claude_api::types::ToolResultContent::Text(t) => t.clone(),
                                claude_api::types::ToolResultContent::Blocks(blocks) => {
                                    format!("[{} content blocks]", blocks.len())
                                }
                            };
                            TuiAgentEvent::ToolResult {
                                tool_id: id,
                                tool_name: name,
                                output,
                                is_error: result.is_error,
                            }
                        }
                        AgentEvent::ToolUsePermissionNeeded { id, name, input } => {
                            TuiAgentEvent::PermissionRequest {
                                tool_id: id,
                                tool_name: name.clone(),
                                description: format!("Tool {} needs permission", name),
                                command: input
                                    .get("command")
                                    .and_then(|v| v.as_str())
                                    .map(String::from),
                                file_path: input
                                    .get("file_path")
                                    .and_then(|v| v.as_str())
                                    .map(String::from),
                            }
                        }
                        AgentEvent::UsageUpdate { usage } => {
                            let cost_usd = calculate_cost(
                                &current_model,
                                usage.input_tokens,
                                usage.output_tokens,
                            );
                            TuiAgentEvent::UsageUpdate {
                                input_tokens: usage.input_tokens,
                                output_tokens: usage.output_tokens,
                                cost_usd,
                            }
                        }
                        AgentEvent::Error { message } => TuiAgentEvent::Error(message),
                        AgentEvent::UserQuestionNeeded { question, options } => {
                            TuiAgentEvent::UserQuestionRequest {
                                question,
                                options: options.and_then(|v| {
                                    v.as_array().map(|arr| {
                                        arr.iter()
                                            .filter_map(|item| item.as_str().map(String::from))
                                            .collect()
                                    })
                                }),
                            }
                        }
                        AgentEvent::StreamingThinking { thinking: _ } => {
                            // Ignore thinking events - we just show quotes and timer
                            continue;
                        }
                        // Events that don't need TUI forwarding.
                        AgentEvent::TurnStarted { .. }
                        | AgentEvent::Compacting
                        | AgentEvent::CompactionDone => continue,

                        // Signal TUI that the assistant turn is complete.
                        AgentEvent::TurnCompleted { .. } | AgentEvent::Completed { .. } => {
                            turn_completed = true;
                            let _ = bridge_tui_tx.send(TuiAgentEvent::AssistantDone);
                            // Don't send ThinkingDone here - it's sent when thinking completes
                            continue;
                        }
                    };
                    if bridge_tui_tx.send(tui_event).is_err() {
                        break;
                    }
                }
                // Safety net: only fires if TurnCompleted/Completed was never received
                // (e.g. agent error/panic), ensuring TUI exits streaming mode.
                if !turn_completed {
                    let _ = bridge_tui_tx.send(TuiAgentEvent::AssistantDone);
                }
            });

            // Reset the abort flag so a previous Esc/Ctrl+C doesn't
            // immediately abort this new turn.
            agent_abort.store(false, std::sync::atomic::Ordering::Release);

            // Spawn the agent loop as a task so we can race it against the
            // ctrl+b background signal. Clone the conversation for the task;
            // on normal completion we swap the updated clone back.
            let mut agent_conv = conversation.clone();
            let agent_loop = std::sync::Arc::new(agent_loop);
            let agent_loop_ref = agent_loop.clone();

            let mut agent_handle = tokio::spawn(async move {
                let result = agent_loop_ref.run(&mut agent_conv).await;
                (agent_conv, result)
            });

            // Race agent completion against ctrl+b background signal.
            let bg_signal = background_notify.notified();
            tokio::pin!(bg_signal);

            let mut was_backgrounded = false;
            let mut agent_result = None;
            let mut mid_turn_queue: Vec<UserMessage> = Vec::new();

            // Race agent completion against ctrl+b and mid-turn messages.
            // ChangePermissionMode and user-question answers must be processed
            // immediately (they affect the running agent via shared state).
            // Other messages (including background agent completions) are buffered
            // and re-injected after the turn so they're not lost.
            loop {
                tokio::select! {
                    res = &mut agent_handle => {
                        agent_result = Some(res);
                        break;
                    }
                    _ = &mut bg_signal => {
                        was_backgrounded = true;
                        break;
                    }
                    msg = user_rx.recv() => {
                        match msg {
                            Some(UserMessage::Prompt(ref text)) if text.starts_with("__user_question_answer:") => {
                                let answer = text.trim_start_matches("__user_question_answer:").to_string();
                                if let Some(sender) = agent_pending_question.lock().await.take() {
                                    let _ = sender.send(answer);
                                }
                            }
                            Some(UserMessage::Control(ControlCommand::ChangePermissionMode(mode_str))) => {
                                let new_mode: claude_permissions::PermissionMode = mode_str.parse().unwrap_or_default();
                                if let Ok(mut m) = live_permission_mode.lock() {
                                    *m = new_mode;
                                }
                            }
                            Some(msg) => {
                                mid_turn_queue.push(msg);
                            }
                            None => break,
                        }
                    }
                }
            }

            // Re-inject any messages that arrived mid-turn (background agent
            // completions, user prompts, etc.) so the next REPL iteration
            // picks them up instead of losing them.
            for msg in mid_turn_queue {
                let _ = user_tx_agent.send(msg);
            }

            if was_backgrounded {
                info!("Agent task moved to background by user (ctrl+b)");

                // Revert main conversation — remove the user message we pushed
                // so the user can submit new prompts on a clean state.
                if msg_count_before_turn > 0 {
                    let msgs = conversation.messages();
                    if let Some(pre_uuid) = msgs.get(msg_count_before_turn - 1).map(|m| m.uuid.clone()) {
                        conversation.truncate_to(&pre_uuid);
                    }
                } else {
                    conversation.replace_messages(vec![]);
                }

                // The agent task + bridge keep running in the background.
                // Spawn a watcher that sends completion notification to the TUI
                // AND injects the result as a user turn so the main agent sees it.
                let bg_tui_tx = tui_tx.clone();
                let bg_user_tx = user_tx_agent.clone();
                let bg_id = uuid::Uuid::new_v4().to_string();
                let task_desc = user_text.chars().take(60).collect::<String>();
                let _ = bg_tui_tx.send(TuiAgentEvent::BackgroundTaskUpdate {
                    id: bg_id.clone(),
                    description: task_desc.clone(),
                    task_type: claude_tui::events::BgTaskType::LocalAgent,
                    status: claude_tui::events::BgTaskStatus::Running,
                });
                tokio::spawn(async move {
                    let (completion_text, succeeded) = match agent_handle.await {
                        Ok((conv, result)) => {
                            info!(exit_reason = ?result.exit_reason, "background agent completed");
                            let output = extract_final_assistant_text(&conv, &result.exit_reason);
                            (format!(
                                "<task-notification>\n\
                                 <task-id>{}</task-id>\n\
                                 <status>completed</status>\n\
                                 <summary>Background task \"{}\" completed</summary>\n\
                                 <result>\n{}\n</result>\n\
                                 </task-notification>\n\
                                 Full transcript available at: {}",
                                bg_id, task_desc, output, bg_id
                            ), true)
                        }
                        Err(e) => {
                            tracing::error!("background agent panicked: {e}");
                            (format!(
                                "<task-notification>\n\
                                 <task-id>{}</task-id>\n\
                                 <status>failed</status>\n\
                                 <summary>Background task \"{}\" failed: {}</summary>\n\
                                 </task-notification>",
                                bg_id, task_desc, e
                            ), false)
                        }
                    };

                    // Inject completion as a user turn so the main agent responds.
                    let _ = bg_user_tx.send(UserMessage::Prompt(completion_text));

                    let _ = bg_tui_tx.send(TuiAgentEvent::BackgroundTaskUpdate {
                        id: bg_id,
                        description: task_desc,
                        task_type: claude_tui::events::BgTaskType::LocalAgent,
                        status: if succeeded { claude_tui::events::BgTaskStatus::Completed } else { claude_tui::events::BgTaskStatus::Failed },
                    });
                });

                // Abort the bridge: background agent events must not appear in the
                // foreground conversation. The agent uses `let _ =` for all event
                // sends so dropping core_event_rx here is safe — the agent continues
                // running and the watcher above handles completion via bg_tui_tx.
                bridge_handle.abort();
            } else {
                // Normal foreground completion.
                match agent_result.unwrap() {
                    Ok((updated_conv, result)) => {
                        conversation = updated_conv;
                        info!(
                            exit_reason = ?result.exit_reason,
                            turns = result.turn_count,
                            "agent loop completed for user turn"
                        );

                        // Surface error exit reasons to the TUI so the user sees
                        // what went wrong instead of a blank screen.
                        let error_msg = match &result.exit_reason {
                            ExitReason::ModelError(e) => Some(e.clone()),
                            ExitReason::ImageError(e) => Some(e.clone()),
                            ExitReason::PromptTooLong => {
                                Some("Prompt too long: context window exceeded".to_string())
                            }
                            _ => None,
                        };
                        if let Some(msg) = error_msg {
                            let _ = tui_tx.send(TuiAgentEvent::Error(msg));
                        }
                    }
                    Err(e) => {
                        tracing::error!("agent task panicked: {e}");
                        let _ = tui_tx.send(TuiAgentEvent::Error(
                            format!("Internal error: {e}"),
                        ));
                    }
                }

                // -- Persist new messages to disk ---------------------------------
                if let Some(ref mut store) = session_store {
                    let all_msgs = conversation.messages();
                    for conv_msg in &all_msgs[msg_count_before_turn..] {
                        let role = match conv_msg.message.role {
                            claude_api::types::Role::User => claude_config::session::MessageRole::User,
                            claude_api::types::Role::Assistant => claude_config::session::MessageRole::Assistant,
                        };
                        let content = {
                            let texts: Vec<&str> = conv_msg.message.content.iter().filter_map(|block| {
                                match block {
                                    claude_api::types::ContentBlock::Text(tb) => Some(tb.text.as_str()),
                                    _ => None,
                                }
                            }).collect();
                            if texts.len() == 1 {
                                serde_json::Value::String(texts[0].to_string())
                            } else if texts.is_empty() {
                                serde_json::to_value(&conv_msg.message.content)
                                    .unwrap_or(serde_json::Value::Null)
                            } else {
                                serde_json::Value::String(texts.join("\n"))
                            }
                        };
                        let mut session_msg = claude_config::session::SessionMessage::new(
                            role,
                            content,
                            conv_msg.parent_uuid.clone(),
                        );
                        session_msg.uuid = conv_msg.uuid.clone();
                        session_msg.timestamp = conv_msg.timestamp;
                        if let Err(e) = store.append(&session_msg) {
                            tracing::error!("failed to persist message to session store: {e}");
                        }
                    }
                    debug!(
                        new_messages = all_msgs.len() - msg_count_before_turn,
                        total = all_msgs.len(),
                        "persisted messages to session store"
                    );
                }

                // Wait for bridge to finish flushing events.
                match tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    bridge_handle,
                ).await {
                    Ok(_) => {}
                    Err(_) => {
                        tracing::warn!("Bridge task did not finish within 2s, aborting");
                    }
                }
            }
        }
    });

    // -- 16. Run the TUI event loop (blocks until quit) ----------------------
    app.run(terminal, tui_rx).await?;

    info!("REPL exited cleanly");
    Ok(())
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Resolve the model to use from CLI flags, settings, and defaults.
fn resolve_model(cli: &Cli, settings: &claude_config::Settings) -> ModelId {
    // CLI flag (--model / -m) takes highest priority.
    if let Some(ref m) = cli.model {
        if !m.is_empty() {
            return ModelId::new(normalize_model_alias(m));
        }
    }
    // CC_MODEL / ANTHROPIC_MODEL env var (uses get_non_empty, filters empty strings).
    if let Some(m) = claude_config::env::EnvVars::model_override() {
        return ModelId::new(normalize_model_alias(&m));
    }
    // Settings file.
    if let Some(ref m) = settings.model {
        if !m.is_empty() {
            return ModelId::new(normalize_model_alias(m));
        }
    }
    default_model()
}

/// Normalize short model aliases to full API model IDs.
/// e.g. "sonnet" → "claude-sonnet-4-6", "opus" → "claude-opus-4-6"
fn normalize_model_alias(m: &str) -> String {
    match m.to_lowercase().as_str() {
        "sonnet" => "claude-sonnet-4-6".to_string(),
        "opus" => "claude-opus-4-6".to_string(),
        "haiku" => "claude-haiku-4-5-20251001".to_string(),
        _ => m.to_string(),
    }
}

/// Apply CLI flag overrides into the settings manager.
fn apply_cli_overrides(cli: &Cli, mgr: &mut SettingsManager) {
    let mut flags = claude_config::Settings::default();

    if cli.verbose {
        flags.verbose = Some(true);
    }
    if let Some(ref m) = cli.model {
        flags.model = Some(m.clone());
    }
    // --add-dir: add directories to include_paths.
    if !cli.add_dir.is_empty() {
        let paths: Vec<String> = cli.add_dir.iter()
            .map(|p| p.display().to_string())
            .collect();
        flags.include_paths = Some(paths);
    }
    // --allowed-tools: set tool allow rules.
    if !cli.allowed_tools.is_empty() {
        flags.allowed_tools = Some(cli.allowed_tools.clone());
    }
    // --disallowed-tools: set tool deny rules.
    if !cli.disallowed_tools.is_empty() {
        flags.denied_tools = Some(cli.disallowed_tools.clone());
    }

    mgr.apply_flags(flags);

    // --settings / --settings-inline: parse JSON and merge at flag tier.
    let settings_json = cli.settings.as_ref().or(cli.settings_inline.as_ref());
    if let Some(ref json_str) = settings_json {
        // Try as file path first, then as raw JSON.
        let content = if std::path::Path::new(json_str).is_file() {
            std::fs::read_to_string(json_str).ok()
        } else {
            Some(json_str.to_string())
        };
        if let Some(content) = content {
            match serde_json::from_str::<claude_config::Settings>(&content) {
                Ok(inline) => {
                    mgr.apply_flags(inline);
                    tracing::debug!("applied --settings overrides");
                }
                Err(e) => {
                    tracing::warn!("--settings: failed to parse JSON: {}", e);
                }
            }
        }
    }
}

/// Build a human-readable description for a tool invocation.
///
/// For file-reading tools, shows the path. For bash, shows the command.
/// Other tools show a compact JSON summary.
pub(crate) fn tool_description(name: &str, input: &serde_json::Value) -> String {
    let obj = input.as_object();
    let name_lower = name.to_lowercase();
    match name_lower.as_str() {
        "read" | "readfile" | "read_file" | "view"
        | "edit" | "editfile" | "edit_file" | "replace"
        | "write" | "writefile" | "write_file" | "create" => {
            obj.and_then(|o| o.get("path").or_else(|| o.get("file_path")))
                .and_then(|v| v.as_str())
                .unwrap_or("?")
                .to_string()
        }
        "bash" | "shell" | "run" | "execute" => {
            let command = obj.and_then(|o| o.get("command"))
                .and_then(|v| v.as_str())
                .unwrap_or("?");
            command.chars().take(120).collect()
        }
        "glob" | "find" | "list" => {
            obj.and_then(|o| o.get("pattern")).and_then(|v| v.as_str())
                .unwrap_or("?").chars().take(120).collect()
        }
        "grep" | "search" | "rg" => {
            let pat = obj.and_then(|o| o.get("pattern")).and_then(|v| v.as_str()).unwrap_or("?");
            let path = obj.and_then(|o| o.get("path")).and_then(|v| v.as_str()).unwrap_or("");
            if path.is_empty() { pat.chars().take(100).collect() }
            else { format!("{} in {}", pat.chars().take(70).collect::<String>(), path) }
        }
        "agent" | "task" | "spawn" | "subagent" => {
            obj.and_then(|o| o.get("prompt").or_else(|| o.get("description")).or_else(|| o.get("task")))
                .and_then(|v| v.as_str()).unwrap_or("?").chars().take(120).collect()
        }
        "todocreate" | "todoread" | "todowrite" | "todoupdate" => {
            obj.and_then(|o| o.get("todos")).and_then(|v| v.as_array())
                .map(|a| format!("{} items", a.len()))
                .unwrap_or_else(|| "update todos".to_string())
        }
        "multiedit" | "multi_edit" => {
            obj.and_then(|o| o.get("file_path").or_else(|| o.get("path")))
                .and_then(|v| v.as_str()).unwrap_or("?").to_string()
        }
        "webfetch" | "fetch" | "web_fetch" => {
            obj.and_then(|o| o.get("url")).and_then(|v| v.as_str())
                .unwrap_or("?").chars().take(100).collect()
        }
        "websearch" | "web_search" => {
            obj.and_then(|o| o.get("query")).and_then(|v| v.as_str())
                .unwrap_or("?").chars().take(100).collect()
        }
        _ => {
            // Try common first-string field; never dump raw json.
            if let Some(obj) = obj {
                for key in &["path", "file_path", "command", "prompt", "query", "pattern", "url", "description"] {
                    if let Some(val) = obj.get(*key).and_then(|v| v.as_str()) {
                        return val.chars().take(120).collect();
                    }
                }
            }
            String::new()
        }
    }
}

/// Calculate estimated API cost based on model name and token counts.
///
/// Pricing per 1M tokens:
///   - opus:   input $15,    output $75
///   - sonnet: input $3,     output $15
///   - haiku:  input $0.25,  output $1.25
fn calculate_cost(model: &str, input_tokens: u64, output_tokens: u64) -> f64 {
    let model_lower = model.to_lowercase();
    let (input_price, output_price) = if model_lower.contains("opus") {
        (15.0_f64, 75.0_f64)
    } else if model_lower.contains("haiku") {
        (0.25_f64, 1.25_f64)
    } else {
        // Default to sonnet pricing (covers sonnet and unknown models).
        (3.0_f64, 15.0_f64)
    };
    (input_tokens as f64 * input_price + output_tokens as f64 * output_price) / 1_000_000.0
}

// ---------------------------------------------------------------------------
// RealAgentSpawner — bridges the AgentSpawner trait to a real AgentLoop
// ---------------------------------------------------------------------------

/// An [`AgentSpawner`] implementation that creates real [`AgentLoop`] instances
/// for sub-agent execution. Each sub-agent gets its own fresh conversation,
/// event channel, and agent loop.
#[derive(Clone)]
struct RealAgentSpawner {
    /// API client (shared with the parent loop).
    client: Arc<AnyClient>,
    /// Retry configuration.
    retry_config: RetryConfig,
    /// Permission checker (shared).
    permission_checker: Arc<PermissionChecker>,
    /// Hook runner (shared).
    hook_runner: Arc<HookRunner>,
    /// Tool registry (shared — sub-agents use the same tool set).
    tool_registry: Arc<claude_tools::ToolRegistry>,
    /// System prompt text inherited from the parent.
    system_prompt: String,
    /// Tool definitions for the API (same as parent).
    tool_definitions: Vec<ToolDefinition>,
    /// Default model (inherited from parent when the request doesn't override).
    default_model: String,
    /// OS name for tool context.
    os: String,
    /// Shell name for tool context.
    shell: String,
    /// Pre-resolved project directory (workspace-local or global).
    project_dir: std::path::PathBuf,
    /// Subagent manager for tracking.
    subagent_manager: Arc<SubagentManager>,
    /// Forward sub-agent tool events to the TUI so they appear in the main output.
    tui_tx: mpsc::UnboundedSender<TuiAgentEvent>,
}

#[async_trait]
impl AgentSpawner for RealAgentSpawner {
    async fn spawn_sync(&self, request: AgentSpawnRequest) -> anyhow::Result<AgentSpawnResult> {
        let started_at = std::time::Instant::now();
        let model = normalize_model_alias(
            &request.model.clone().unwrap_or_else(|| self.default_model.clone()),
        );
        let cwd = request.cwd.clone();

        // Build a system prompt that includes the sub-agent's task context.
        // If the agent type provides a dedicated system prompt (e.g. Explore, Plan),
        // use that instead of the parent's full system prompt.
        let sub_system_prompt = if let Some(ref agent_prompt) = request.system_prompt {
            format!(
                "{}\n\n<sub-agent-instructions>\nYour task:\n{}\n</sub-agent-instructions>",
                agent_prompt, request.prompt
            )
        } else {
            format!(
                "{}\n\n<sub-agent-instructions>\nYou are a sub-agent. Your task:\n{}\n</sub-agent-instructions>",
                self.system_prompt, request.prompt
            )
        };

        // Inject teammate addendum when the agent is part of a team.
        let sub_system_prompt = if request.team_name.is_some() {
            format!("{}\n\n{}", sub_system_prompt, claude_tools::agent::TEAMMATE_ADDENDUM)
        } else {
            sub_system_prompt
        };

        // Create a fresh event channel and forward tool events to the TUI.
        let (event_tx, mut event_rx) = events::event_channel();

        // Forward sub-agent tool calls to the main TUI output stream.
        let fwd_tui_tx = self.tui_tx.clone();
        let agent_id_for_swarm = request.agent_id.to_string();
        let agent_name_for_swarm = request.prompt.chars().take(40).collect::<String>();
        let drain_handle = tokio::spawn(async move {
            let mut tool_uses: usize = 0;
            let mut tokens: u64 = 0;
            let mut last_action = String::new();
            while let Some(evt) = event_rx.recv().await {
                use claude_core::events::AgentEvent as CoreEvent;
                match evt {
                    CoreEvent::ToolUseStarted { id, name, input } => {
                        let desc = tool_description(&name, &input);
                        tool_uses += 1;
                        last_action = format!("{} {}", name, desc.chars().take(50).collect::<String>());
                        let input_json = serde_json::to_string(&input).ok();
                        let _ = fwd_tui_tx.send(TuiAgentEvent::ToolUse {
                            tool_id: id,
                            tool_name: name,
                            description: desc,
                            input_json,
                        });
                        let _ = fwd_tui_tx.send(TuiAgentEvent::SwarmAgentUpdate {
                            agent_id: agent_id_for_swarm.clone(),
                            name: agent_name_for_swarm.clone(),
                            status: claude_tui::events::SwarmAgentState::Running,
                            tool_uses,
                            tokens,
                            last_action: last_action.clone(),
                        });
                    }
                    CoreEvent::TurnCompleted { .. } => {}
                    CoreEvent::UsageUpdate { usage } => {
                        tokens += usage.input_tokens + usage.output_tokens;
                    }
                    CoreEvent::ToolUseCompleted { id, name, result } => {
                        use claude_api::types::ToolResultContent;
                        let output = match &result.content {
                            ToolResultContent::Text(t) => t.clone(),
                            ToolResultContent::Blocks(blocks) => blocks.iter()
                                .filter_map(|b| {
                                    use claude_api::types::ContentBlock;
                                    match b {
                                        ContentBlock::Text(tb) => Some(tb.text.as_str()),
                                        _ => None,
                                    }
                                })
                                .collect::<Vec<_>>().join("\n"),
                        };
                        let _ = fwd_tui_tx.send(TuiAgentEvent::ToolResult {
                            tool_id: id,
                            tool_name: name,
                            output,
                            is_error: result.is_error,
                        });
                    }
                    _ => {}
                }
            }
            (tool_uses, tokens)
        });

        let abort = Arc::new(AtomicBool::new(false));
        let session_id = format!("subagent-{}", request.agent_id);

        // Filter tool definitions to only those allowed by the sub-agent type.
        // A single "*" entry means all tools (including plugin tools registered
        // dynamically at startup) are available to this sub-agent.
        let allowed = &request.allowed_tools;
        let sub_tool_defs: Vec<ToolDefinition> = if allowed.is_empty()
            || allowed.iter().any(|a| a == "*")
        {
            self.tool_definitions.clone()
        } else {
            self.tool_definitions
                .iter()
                .filter(|td| allowed.iter().any(|a| a.eq_ignore_ascii_case(&td.name)))
                .cloned()
                .collect()
        };

        let max_turns = if request.max_turns > 0 {
            request.max_turns
        } else {
            // Default limit for sub-agents to prevent runaway loops.
            30
        };

        let config = AgentLoopConfig {
            model,
            max_turns,
            system_prompt: SystemPrompt::Text(sub_system_prompt),
            tool_definitions: sub_tool_defs,
            compaction: CompactionConfig::default(),
            max_output_tokens: 16_000,
            cwd: cwd.clone(),
            os: self.os.clone(),
            shell: self.shell.clone(),
            session_id,
            project_dir: self.project_dir.clone(),
            effort_level: None,
            max_budget_usd: None,
            json_schema: None,
            denied_path_patterns: Vec::new(),
        };

        // Build the sub-agent loop. Sub-agents get a fresh spawner reference
        // so they can themselves spawn nested sub-agents (up to the turn limit).
        let agent_loop = AgentLoop::new(
            config,
            self.client.clone(),
            self.retry_config.clone(),
            self.permission_checker.clone(),
            self.hook_runner.clone(),
            abort,
            event_tx,
            self.tool_registry.clone(),
        )
        .with_subagent_manager(self.subagent_manager.clone());

        // Run the sub-agent. For fork subagents, pre-populate the conversation
        // with the parent's messages so the sub-agent inherits full context.
        // For all other types, start fresh with just the prompt.
        let mut conversation = Conversation::new(uuid::Uuid::new_v4().to_string());
        if !request.fork_messages.is_empty() {
            for msg in &request.fork_messages {
                match msg.role {
                    claude_api::types::Role::User => {
                        // Extract text from user messages for push_user.
                        // For non-text content (tool results etc.) push as assistant
                        // placeholder to preserve alternating role constraint.
                        let text = msg.content.iter()
                            .filter_map(|b| {
                                if let claude_api::types::ContentBlock::Text(tb) = b {
                                    Some(tb.text.as_str())
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        if !text.is_empty() {
                            conversation.push_user(text);
                        }
                    }
                    claude_api::types::Role::Assistant => {
                        conversation.push_assistant(msg.clone());
                    }
                }
            }
        }
        // Always append the fork directive as the final user turn.
        conversation.push_user(&request.prompt);

        let result = agent_loop.run(&mut conversation).await;

        // Wait for the event drain to finish and collect stats.
        let (final_tool_uses, final_tokens) = drain_handle.await.unwrap_or((0, 0));
        let duration_ms = started_at.elapsed().as_millis() as u64;

        // Extract the final assistant text from the conversation.
        let output = extract_final_assistant_text(&conversation, &result.exit_reason);

        info!(
            agent_id = %request.agent_id,
            exit_reason = ?result.exit_reason,
            turns = result.turn_count,
            duration_ms,
            tool_uses = final_tool_uses,
            tokens = final_tokens,
            "sub-agent completed"
        );

        Ok(AgentSpawnResult {
            output,
            transcript_path: None,
            total_tokens: final_tokens,
            tool_uses: final_tool_uses,
            duration_ms,
        })
    }

    async fn spawn_background(&self, request: AgentSpawnRequest) -> anyhow::Result<()> {
        // spawn_background is not directly called by the AgentTool — it uses
        // spawn_sync wrapped in a tokio::spawn. This method exists for
        // completeness and simply delegates.
        let _ = self.spawn_sync(request).await?;
        Ok(())
    }
}

// Implement SubagentRunner so SubagentManager can spawn real background agents
// using the same infrastructure as RealAgentSpawner.
impl SubagentRunner for RealAgentSpawner {
    fn spawn_background(&self, config: SubagentConfig) -> tokio::task::JoinHandle<()> {
        // Convert SubagentConfig to AgentSpawnRequest and delegate to spawn_sync.
        let request = AgentSpawnRequest {
            agent_id: config.agent_id,
            prompt: config.prompt,
            description: String::new(),
            model: config.model,
            cwd: config.cwd,
            allowed_tools: Vec::new(),
            max_turns: config.max_turns,
            use_worktree: config.use_worktree,
            name: config.name,
            team_name: config.team_name,
            mode: config.mode,
            run_in_background: config.run_in_background,
            system_prompt: None,
            fork_messages: Vec::new(),
        };

        let spawner = self.clone();
        tokio::spawn(async move {
            let _ = spawner.spawn_sync(request).await;
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // -- tool_description -----------------------------------------------------

    #[test]
    fn tool_description_read_shows_path() {
        let input = json!({"file_path": "/src/main.rs"});
        assert_eq!(tool_description("Read", &input), "/src/main.rs");
    }

    #[test]
    fn tool_description_bash_shows_command() {
        let input = json!({"command": "ls -la /tmp"});
        assert_eq!(tool_description("Bash", &input), "ls -la /tmp");
    }

    #[test]
    fn tool_description_bash_truncates_long_command() {
        let long_cmd = "a".repeat(200);
        let input = json!({"command": long_cmd});
        let desc = tool_description("bash", &input);
        assert_eq!(desc.len(), 120);
    }

    #[test]
    fn tool_description_edit_shows_path() {
        let input = json!({"file_path": "/src/lib.rs", "old_string": "foo", "new_string": "bar"});
        assert_eq!(tool_description("Edit", &input), "/src/lib.rs");
    }

    #[test]
    fn tool_description_unknown_tool_falls_back_to_known_fields() {
        // Unknown tool with a known field ("description") — should extract it.
        let input = json!({"description": "custom action"});
        let desc = tool_description("CustomTool", &input);
        assert_eq!(desc, "custom action");

        // Unknown tool with no known fields — returns empty.
        let input2 = json!({"key": "value"});
        let desc2 = tool_description("CustomTool", &input2);
        assert!(desc2.is_empty());
    }

    // -- calculate_cost -------------------------------------------------------

    #[test]
    fn calculate_cost_opus_pricing() {
        // 1M input tokens at $15, 1M output tokens at $75
        let cost = calculate_cost("claude-3-opus-20240229", 1_000_000, 1_000_000);
        assert!((cost - 90.0).abs() < 0.001);
    }

    #[test]
    fn calculate_cost_sonnet_pricing() {
        // 1M input tokens at $3, 1M output tokens at $15
        let cost = calculate_cost("claude-3-sonnet-20240229", 1_000_000, 1_000_000);
        assert!((cost - 18.0).abs() < 0.001);
    }

    #[test]
    fn calculate_cost_haiku_pricing() {
        // 1M input tokens at $0.25, 1M output tokens at $1.25
        let cost = calculate_cost("claude-3-haiku-20240307", 1_000_000, 1_000_000);
        assert!((cost - 1.5).abs() < 0.001);
    }

    #[test]
    fn calculate_cost_zero_tokens() {
        let cost = calculate_cost("claude-3-sonnet-20240229", 0, 0);
        assert!((cost - 0.0).abs() < f64::EPSILON);
    }

    #[test]
    fn calculate_cost_unknown_model_uses_sonnet_pricing() {
        let cost = calculate_cost("some-unknown-model", 1_000_000, 1_000_000);
        // Should default to sonnet pricing
        assert!((cost - 18.0).abs() < 0.001);
    }
}

/// Extract the last assistant text from a completed conversation.
/// Extract displayable text from a session message content field.
///
/// Content may be stored as:
/// - A plain JSON string (single text block) → return as-is
/// - A JSON array of content blocks → collect "text" fields from blocks of type "text"
/// - Anything else (null, number) → return empty string
fn extract_text_from_content(content: &serde_json::Value) -> String {
    match content {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(blocks) => {
            let parts: Vec<&str> = blocks
                .iter()
                .filter_map(|block| {
                    if block.get("type").and_then(|t| t.as_str()) == Some("text") {
                        block.get("text").and_then(|t| t.as_str())
                    } else {
                        None
                    }
                })
                .collect();
            parts.join("\n")
        }
        _ => String::new(),
    }
}

fn extract_final_assistant_text(conversation: &Conversation, exit_reason: &ExitReason) -> String {
    // Walk the conversation messages in reverse to find the last assistant text.
    for msg in conversation.api_messages().iter().rev() {
        if msg.role == claude_api::types::Role::Assistant {
            // Collect all text blocks from the assistant message.
            let mut texts = Vec::new();
            for block in &msg.content {
                if let claude_api::types::ContentBlock::Text(tb) = block {
                    texts.push(tb.text.as_str());
                }
            }
            if !texts.is_empty() {
                return texts.join("\n");
            }
        }
    }
    // Fallback if no text was found.
    match exit_reason {
        ExitReason::Completed => "Sub-agent completed with no text output.".to_string(),
        ExitReason::MaxTurns => "Sub-agent reached maximum turns limit.".to_string(),
        ExitReason::ModelError(e) => format!("Sub-agent error: {}", e),
        other => format!("Sub-agent exited: {:?}", other),
    }
}
