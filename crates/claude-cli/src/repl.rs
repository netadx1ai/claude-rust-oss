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
use tokio::sync::mpsc;
use tracing::{debug, info};

use claude_api::client::{AnthropicClient, ClientConfig};
use claude_api::request::SystemPrompt;
use claude_api::{RetryConfig, ToolDefinition};
use claude_config::auth::resolve_auth;
use claude_config::claude_md::discover_claude_md;
use claude_config::dirs;
use claude_config::env::EnvVars;
use claude_config::models::{default_model, ModelId};
use claude_config::settings::SettingsManager;
use claude_core::agent_loop::{AgentLoop, AgentLoopConfig};
use claude_core::compaction::CompactionConfig;
use claude_core::conversation::Conversation;
use claude_core::events::{self, AgentEvent};
use claude_core::{RelayConfig, start_remote_host};
use claude_permissions::PermissionChecker;
use claude_prompt::builder::{PromptBuildParams, enrich_tool_description};
use claude_prompt::context::build_system_reminder;
use claude_prompt::git_status::capture_git_status;
use claude_skills::hooks::HookRunner;
use claude_skills::loader::{load_project_skills, load_user_skills};
use claude_skills::registry::register_builtin_skills;
use claude_tools::ToolPromptContext;
use claude_tui::app::App;
use claude_tui::events::AgentEvent as TuiAgentEvent;
use claude_tui::permission::PermissionResponse;
use claude_tui::slash::{ControlCommand, UserMessage};
use claude_tui::theme::Theme;

use crate::cli::Cli;

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Run the interactive REPL.
pub async fn run(cli: &Cli, permission_mode: claude_permissions::PermissionMode) -> Result<()> {
    // -- 1. Working directory & project dirs ---------------------------------
    let cwd = std::env::current_dir().context("failed to determine working directory")?;
    let _proj_dir = dirs::project_dir(&cwd);
    dirs::ensure_dirs().ok(); // best-effort
    dirs::ensure_project_dirs(&_proj_dir).ok();

    info!(cwd = %cwd.display(), "initialising REPL");

    // -- 2. Load & merge settings --------------------------------------------
    let mut settings_mgr = SettingsManager::load(&cwd).context("failed to load settings")?;
    apply_cli_overrides(cli, &mut settings_mgr);
    let settings = settings_mgr.merged.clone();

    debug!(?settings, "merged settings");

    // -- 3. Resolve authentication -------------------------------------------
    let auth = resolve_auth().await.context(
        "no authentication credentials found. Set CC_API_KEY, \
         CC_SESSION_TOKEN, or run `clauderust login`.",
    )?;
    info!(method = ?auth.method, "authenticated");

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

    let api_client = Arc::new(AnthropicClient::new(ClientConfig {
        api_key: auth.token.clone(),
        auth_method,
        provider,
        base_url: final_base_url,
        ..ClientConfig::default()
    }));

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
    let memory_dir = dirs::project_memory_dir(&_proj_dir);
    let memory_dir_str = memory_dir.display().to_string();
    let memory_file_exists = memory_dir.join("MEMORY.md").exists();
    let auto_memory = if memory_file_exists {
        std::fs::read_to_string(memory_dir.join("MEMORY.md")).ok()
    } else {
        None
    };

    // -- 7. Theme ------------------------------------------------------------
    let theme: Theme = settings.theme.map(Theme::from).unwrap_or_default();
    let vim_mode = matches!(
        settings.editor_mode,
        Some(claude_config::settings::EditorMode::Vim)
    );

    // -- 8. Tool registry & definitions --------------------------------------
    let tool_registry = Arc::new(claude_tools::register_builtin_tools());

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

    info!(
        tool_count = tool_definitions.len(),
        "registered {} tool definitions for the API",
        tool_definitions.len()
    );

    // -- 9. Permission checker -----------------------------------------------
    let permission_checker = Arc::new(PermissionChecker::new(permission_mode, Vec::new()));

    // -- 10. Abort signal ----------------------------------------------------
    let abort = Arc::new(AtomicBool::new(false));

    // -- 11. Hook runner (empty for now) -------------------------------------
    let hook_runner = Arc::new(HookRunner::empty());

    // -- 12. Channels --------------------------------------------------------
    //
    // user_tx  -> user_rx   : user text from TUI to agent task
    // tui_tx   -> tui_rx    : TuiAgentEvent from agent task to TUI
    // perm_tx  -> _perm_rx  : permission responses from TUI to agent
    // uq_tx    -> uq_rx     : user question requests from AskUserQuestion tool to TUI
    let (user_tx, mut user_rx) = mpsc::unbounded_channel::<UserMessage>();
    let (tui_tx, tui_rx) = mpsc::unbounded_channel::<TuiAgentEvent>();
    let (perm_tx, mut perm_rx) = mpsc::unbounded_channel::<(String, PermissionResponse)>();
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
    let terminal = App::setup_terminal().context("failed to initialise terminal")?;

    // -- 14. Build the TUI App -----------------------------------------------
    let notifications_enabled = settings.notifications_enabled.unwrap_or(false);
    let mut app = App::new_with_abort(theme, vim_mode, user_tx, perm_tx, notifications_enabled, abort.clone());
    app.status.model = model.to_string();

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

    // -- 14b. Build the full system prompt (after tools + skills are known) ----
    //
    // We deferred system prompt construction until here so that tool_names and
    // skill descriptions can be populated from the registries.
    let system_prompt = if let Some(ref custom) = cli.system_prompt {
        custom.clone()
    } else {
        let tool_names: Vec<String> = tool_definitions.iter().map(|t| t.name.clone()).collect();

        let prompt_params = PromptBuildParams {
            tool_names,
            model: model.clone(),
            mcp_instructions: Vec::new(),
            settings: settings.clone(),
            brief_mode: false,
            auto_memory: auto_memory.clone(),
            language: None,
            output_style: None,
            scratchpad: None,
            cwd: cwd.display().to_string(),
            is_git_repo,
            platform: std::env::consts::OS.to_string(),
            shell: shell_name.clone(),
            os_version: os_version.clone(),
            include_git_instructions: true,
            git_co_author_line: None,
            git_pr_footer: None,
            sotto_voce: true,
            fork_context: None,
            memory_dir: memory_dir_str.clone(),
            memory_file_exists,
            skill_descriptions: skill_items.clone(),
        };

        let blocks = claude_prompt::build_system_prompt(&prompt_params);
        let mut prompt_text: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n\n");

        // Append system-reminder context (CLAUDE.md, git status, date).
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let reminder = build_system_reminder(
            &claude_md_files,
            git_status.as_deref(),
            &today,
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
        app.output.push(OutputMessage::User(prompt.clone()));
        app.mode = AppMode::Streaming;
        app.status.mode = AppMode::Streaming;
    }

    // -- 15. Fork handling (--fork) -------------------------------------------
    let fork_session_id = cli.fork.clone();

    // -- 15b. Drain permission responses from TUI ----------------------------
    //
    // perm_rx receives (tool_id, PermissionResponse) pairs from the TUI when
    // the user responds to a permission or diff dialog. For now we log them;
    // full wiring into AgentLoop's per-turn permission channel is a future
    // enhancement once AgentLoop exposes a response-injection API.
    tokio::spawn(async move {
        while let Some((tool_id, response)) = perm_rx.recv().await {
            tracing::debug!(tool_id = %tool_id, ?response, "permission response from TUI");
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

    tokio::spawn(async move {
        let skill_registry = agent_skill_registry;

        // Session-level conversation state persists across user turns.
        // In remote mode, reuse the session_id so relay can find the session.
        let session_id = remote_session_id_for_task
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let mut conversation = Conversation::new(session_id.clone());

        // If --fork was specified, load messages from the source session and
        // create a forked session via SessionStore::fork().
        if let Some(ref source_session_id) = fork_session_id {
            let proj_dir = dirs::project_dir(&cwd);
            let source_dir = dirs::session_dir(&proj_dir, source_session_id);
            let new_dir = dirs::session_dir(&proj_dir, &session_id);
            let cwd_str = cwd.to_string_lossy().to_string();

            match claude_config::SessionStore::open(&source_dir, &cwd_str) {
                Ok(source_store) => {
                    // Find the last message UUID in the source session.
                    match source_store.read_all() {
                        Ok(messages) => {
                            if let Some(last_msg) = messages.last() {
                                match source_store.fork(&new_dir, &last_msg.uuid, &cwd_str) {
                                    Ok(_new_store) => {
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
                UserMessage::Control(ctrl) => {
                    match ctrl {
                        ControlCommand::ClearConversation => {
                            conversation = Conversation::new(
                                uuid::Uuid::new_v4().to_string(),
                            );
                            info!("conversation cleared");
                        }
                        ControlCommand::ResumeSession(session_id_or_name) => {
                            let proj_dir = dirs::project_dir(&cwd);
                            let session_dir = dirs::session_dir(&proj_dir, &session_id_or_name);
                            let cwd_str = cwd.to_string_lossy().to_string();
                            match claude_config::SessionStore::open(&session_dir, &cwd_str) {
                                Ok(store) => {
                                    match store.read_all() {
                                        Ok(messages) => {
                                            let new_conv = Conversation::new(session_id_or_name.clone());
                                            conversation = new_conv;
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
                                                session = %session_id_or_name,
                                                message_count = messages.len(),
                                                "resumed session"
                                            );
                                        }
                                        Err(e) => {
                                            tracing::error!("failed to read session: {e}");
                                        }
                                    }
                                }
                                Err(e) => {
                                    tracing::error!("failed to open session {session_id_or_name}: {e}");
                                }
                            }
                        }
                        ControlCommand::RenameSession(name) => {
                            info!(name = %name, "session renamed");
                            // Session metadata rename is a future enhancement.
                        }
                        ControlCommand::ChangeModel(new_model) => {
                            current_model = new_model.clone();
                            info!(model = %new_model, "model changed mid-session");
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
                    }
                    continue; // Don't run agent loop for control commands.
                }
            };

            // Expand slash commands to skill prompts before adding to conversation.
            // `/skillname [args]` → skill.prompt + "\n\n" + args (if any).
            let effective_text = if user_text.starts_with('/') {
                let without_slash = &user_text[1..];
                let (skill_name, args) = match without_slash.find(' ') {
                    Some(pos) => (&without_slash[..pos], without_slash[pos + 1..].trim()),
                    None => (without_slash.trim(), ""),
                };
                if let Some(skill) = skill_registry.get(skill_name) {
                    let mut prompt = skill.prompt.clone();
                    if !args.is_empty() {
                        prompt.push_str("\n\n");
                        prompt.push_str(args);
                    }
                    debug!(skill = skill_name, args, "expanded skill slash command");
                    prompt
                } else {
                    // Unknown slash command — pass through unchanged.
                    user_text.clone()
                }
            } else {
                user_text.clone()
            };

            // Add user message to conversation.
            conversation.push_user(&effective_text);

            // Create a fresh event channel for this turn.
            let (core_event_tx, mut core_event_rx) = events::event_channel();

            // Build the AgentLoop config for this turn.
            let turn_config = AgentLoopConfig {
                model: current_model.clone(),
                max_turns: 0, // unlimited
                system_prompt: SystemPrompt::Text(system_prompt.clone()),
                tool_definitions: tool_definitions.clone(),
                compaction: CompactionConfig::default(),
                max_output_tokens: 16_000,
                cwd: cwd.clone(),
                os: os_name.clone(),
                shell: shell_name.clone(),
                session_id: session_id.clone(),
                effort_level: settings.effort_level.clone(),
            };

            // Build the AgentLoop for this turn.
            let agent_loop = AgentLoop::new(
                turn_config,
                agent_client.clone(),
                RetryConfig::default(),
                permission_checker.clone(),
                hook_runner.clone(),
                agent_abort.clone(),
                core_event_tx,
                tool_registry.clone(),
            )
            .with_user_question_tx(agent_uq_tx.clone());

            // Spawn a bridge task that forwards core AgentEvents to TUI events
            // and (in remote mode) also tees them to the relay broadcast channel.
            let bridge_tui_tx = tui_tx.clone();
            let bridge_relay_tee = relay_tee_tx_for_task.clone();
            let bridge_handle = tokio::spawn(async move {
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
                        AgentEvent::UsageUpdate { usage } => TuiAgentEvent::UsageUpdate {
                            input_tokens: usage.input_tokens,
                            output_tokens: usage.output_tokens,
                            cost_usd: 0.0,
                        },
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
                            let _ = bridge_tui_tx.send(TuiAgentEvent::AssistantDone);
                            // Don't send ThinkingDone here - it's sent when thinking completes
                            continue;
                        }
                    };
                    if bridge_tui_tx.send(tui_event).is_err() {
                        break;
                    }
                }
            });

            // Run the agent loop for this user turn. The loop drives the
            // full conversation including multi-turn tool use.
            let result = agent_loop.run(&mut conversation).await;

            info!(
                exit_reason = ?result.exit_reason,
                turns = result.turn_count,
                "agent loop completed for user turn"
            );

            // The bridge task will end once core_event_tx is dropped (when
            // agent_loop goes out of scope). Wait for it to flush events.
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            bridge_handle.abort();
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
            return ModelId::new(m.clone());
        }
    }
    // CC_MODEL / ANTHROPIC_MODEL env var (uses get_non_empty, filters empty strings).
    if let Some(m) = claude_config::env::EnvVars::model_override() {
        return ModelId::new(m);
    }
    // Settings file.
    if let Some(ref m) = settings.model {
        if !m.is_empty() {
            return ModelId::new(m.clone());
        }
    }
    default_model()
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

    mgr.apply_flags(flags);
}

/// Build a human-readable description for a tool invocation.
///
/// For file-reading tools, shows the path. For bash, shows the command.
/// Other tools show a compact JSON summary.
pub(crate) fn tool_description(name: &str, input: &serde_json::Value) -> String {
    let obj = input.as_object();
    let name_lower = name.to_lowercase();
    match name_lower.as_str() {
        "read" | "readfile" | "read_file" | "view" => {
            let path = obj
                .and_then(|o| o.get("path").or_else(|| o.get("file_path")))
                .and_then(|v| v.as_str())
                .unwrap_or("?");
            format!("{path}")
        }
        "edit" | "editfile" | "edit_file" | "replace" | "write" | "writefile" | "write_file" | "create" => {
            let path = obj
                .and_then(|o| o.get("path").or_else(|| o.get("file_path")))
                .and_then(|v| v.as_str())
                .unwrap_or("?");
            format!("{path}")
        }
        "bash" | "shell" | "run" | "execute" => {
            let command = obj.and_then(|o| o.get("command"))
                .and_then(|v| v.as_str())
                .unwrap_or("?");
            command.chars().take(120).collect()
        }
        _ => serde_json::to_string(input)
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect(),
    }
}
