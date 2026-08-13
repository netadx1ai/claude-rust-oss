//! Non-interactive `--print` mode.
//!
//! Reads a prompt from the CLI argument or stdin, sends a single API request,
//! streams the response to stdout, and exits.

use std::io::{self, Read as _, Write as _};

use anyhow::{bail, Context, Result};
use futures::StreamExt;
use tracing::{debug, info};

use claude_api::client::{AnthropicClient, ClientConfig};
use claude_api::request::{MessageParam, MessagesRequestBuilder, SystemPrompt};
use claude_api::streaming::{Delta, StreamEvent};
use claude_api::types::ContentBlock;
use claude_config::auth::resolve_auth;
use claude_config::env::EnvVars;
use claude_config::models::{default_model, ModelId};
use claude_config::settings::SettingsManager;
use claude_permissions::PermissionMode;

use claude_config::dirs;
use claude_config::session::MessageRole;
use claude_skills::loader::{load_project_skills, load_user_skills};
use claude_skills::registry::register_builtin_skills;

use crate::cli::{Cli, OutputFormat};

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

/// Run print mode: single prompt → streamed response → exit.
pub async fn run(cli: &Cli, _permission_mode: PermissionMode) -> Result<()> {
    // ── Resolve prompt ──────────────────────────────────────────
    let prompt = resolve_prompt(cli)?;
    debug!(len = prompt.len(), "resolved prompt");

    // ── Settings ────────────────────────────────────────────────
    let cwd = std::env::current_dir().unwrap_or_default();
    let settings_mgr = SettingsManager::load(&cwd).unwrap_or_else(|_| {
        // Gracefully fall back if settings can't be loaded.
        SettingsManager::load(std::path::Path::new("/tmp")).expect("fallback settings")
    });
    let settings = &settings_mgr.merged;

    // ── Auth & client ───────────────────────────────────────────
    let auth = resolve_auth().await.context("authentication required for print mode")?;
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

    // Proactively refresh OAuth token if near expiry (print mode is a single shot).
    let effective_token = if auth.method == claude_config::auth::AuthMethod::OAuth {
        let tm = claude_config::TokenManager::new(auth.clone(), claude_config::auth::OAuthConfig::claude_ai());
        match tm.get_valid_token().await {
            Ok(tok) => tok,
            Err(_) => auth.token.clone(),
        }
    } else {
        auth.token.clone()
    };

    let client = AnthropicClient::new(ClientConfig {
        api_key: effective_token,
        auth_method,
        provider,
        base_url: final_base_url,
        ..ClientConfig::default()
    });

    // ── Model ───────────────────────────────────────────────────
    let model = if let Some(ref m) = cli.model {
        ModelId::new(m.clone())
    } else if let Some(ref m) = settings.model {
        ModelId::new(m.clone())
    } else {
        default_model()
    };

    // ── Resolve session to resume or fork ────────────────────────
    // Determine which session ID to load messages from (if any).
    let resume_session_id: Option<String> = cli.resume.clone().or_else(|| cli.fork.clone());

    // Load previous messages from the session store when resuming or forking.
    let workspace_local = settings.workspace_local.unwrap_or(false);
    let proj_dir = dirs::resolve_project_dir(&cwd, workspace_local);
    if workspace_local {
        dirs::ensure_project_dirs(&proj_dir).ok();
    }
    let session_messages: Vec<MessageParam> = if let Some(ref sid) = resume_session_id {
        let session_dir = dirs::session_dir(&proj_dir, sid);
        let cwd_str = cwd.to_string_lossy().to_string();
        match claude_config::SessionStore::open(&session_dir, &cwd_str) {
            Ok(store) => match store.read_all() {
                Ok(messages) => {
                    info!(session = %sid, count = messages.len(), "loaded session messages");
                    messages
                        .iter()
                        .filter_map(|msg| {
                            let role = match msg.role {
                                MessageRole::User => "user",
                                MessageRole::Assistant => "assistant",
                                _ => return None,
                            };
                            let text = msg.content.as_str()?;
                            Some(MessageParam {
                                role: role.to_string(),
                                content: vec![ContentBlock::Text(claude_api::types::TextBlock {
                                    text: text.to_string(),
                                    cache_control: None,
                                    citations: Vec::new(),
                                })],
                            })
                        })
                        .collect()
                }
                Err(e) => {
                    tracing::error!("failed to read session {sid}: {e}");
                    vec![]
                }
            },
            Err(e) => {
                tracing::error!("failed to open session {sid}: {e}");
                vec![]
            }
        }
    } else {
        vec![]
    };

    // Compute fork_context for the system prompt when --fork is specified.
    let fork_context: Option<(String, String)> = if let Some(ref fork_id) = cli.fork {
        let msg_count = session_messages.len();
        Some((
            fork_id.clone(),
            format!("Forked from session {fork_id} with {msg_count} messages"),
        ))
    } else {
        None
    };

    // Build skill descriptions for the system prompt.
    let skill_descriptions: Vec<(String, String)> = {
        let mut registry = register_builtin_skills();
        for skill in load_user_skills().unwrap_or_default() {
            registry.register(skill);
        }
        for skill in load_project_skills(&cwd).unwrap_or_default() {
            registry.register(skill);
        }
        registry
            .list_invocable()
            .into_iter()
            .map(|s| (format!("/{}", s.name), s.description.clone()))
            .collect()
    };

    // ── System prompt ───────────────────────────────────────────
    // Use the full prompt builder for rich context, matching the REPL.
    let system_prompt = if let Some(ref custom) = cli.system_prompt {
        let mut sp = custom.clone();
        if let Some(ref append) = cli.append_system_prompt {
            sp.push('\n');
            sp.push_str(append);
        }
        sp
    } else {
        use claude_config::claude_md::discover_claude_md;
        use claude_prompt::builder::PromptBuildParams;
        use claude_prompt::context::build_system_reminder;
        use claude_prompt::git_status::capture_git_status;

        let os_version = std::process::Command::new("uname").arg("-rs").output().ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| std::env::consts::OS.to_string());
        let is_git_repo = std::process::Command::new("git")
            .args(["rev-parse", "--is-inside-work-tree"])
            .current_dir(&cwd)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let shell_name = std::env::var("SHELL")
            .unwrap_or_else(|_| "/bin/sh".to_string())
            .rsplit('/').next().unwrap_or("sh").to_string();
        let memory_dir = dirs::project_memory_dir(&proj_dir);
        // When workspace_local=true, proj_dir is already {cwd}/.claude/ so
        // memory_dir resolves to {cwd}/.claude/memory/ automatically.
        let memory_file_exists = memory_dir.join("MEMORY.md").exists();
        let auto_memory = if memory_file_exists {
            std::fs::read_to_string(memory_dir.join("MEMORY.md")).ok()
        } else { None };

        let params = PromptBuildParams {
            tool_names: vec![],
            model: model.clone(),
            mcp_instructions: vec![],
            settings: settings.clone(),
            brief_mode: false,
            auto_memory,
            language: None,
            output_style: None,
            scratchpad: None,
            cwd: cwd.display().to_string(),
            is_git_repo,
            platform: std::env::consts::OS.to_string(),
            shell: shell_name,
            os_version,
            include_git_instructions: false,
            git_co_author_line: None,
            git_pr_footer: None,
            sotto_voce: true,
            fork_context,
            memory_dir: memory_dir.display().to_string(),
            memory_file_exists,
            skill_descriptions,
            memory_mode: claude_prompt::builder::MemoryMode::File,
        };

        let blocks = claude_prompt::build_system_prompt(&params);
        let mut sp: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n\n");

        // Append system-reminder context.
        let claude_md_files = discover_claude_md(&cwd).unwrap_or_default();
        let git_status = capture_git_status(&cwd);
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let reminder = build_system_reminder(&claude_md_files, git_status.as_deref(), &today);
        sp.push_str("\n\n");
        sp.push_str(&reminder);

        if let Some(ref append) = cli.append_system_prompt {
            sp.push('\n');
            sp.push_str(append);
        }

        // Append custom_instructions from settings (matches JS customInstructions).
        if let Some(ref instructions) = settings.custom_instructions {
            if !instructions.is_empty() {
                sp.push_str("\n\n");
                sp.push_str(instructions);
            }
        }

        sp
    };

    // ── Build request ───────────────────────────────────────────
    // Prepend session history messages (from --resume / --fork), then add the
    // new user prompt.
    let mut all_messages = session_messages;

    // --file: inject file contents as context before the user prompt
    if !cli.file.is_empty() {
        let mut file_parts = Vec::new();
        for spec in &cli.file {
            let path = std::path::Path::new(spec);
            match std::fs::read_to_string(path) {
                Ok(content) => {
                    const MAX_FILE_SIZE: usize = 1_000_000; // 1MB per file
                    let content = if content.len() > MAX_FILE_SIZE {
                        tracing::warn!("--file: {} truncated to 1MB", spec);
                        content[..MAX_FILE_SIZE].to_string()
                    } else {
                        content
                    };
                    file_parts.push(format!(
                        "<file path=\"{}\">\n{}\n</file>",
                        path.display(),
                        content
                    ));
                }
                Err(e) => {
                    tracing::warn!("--file: failed to read {}: {}", spec, e);
                }
            }
        }
        if !file_parts.is_empty() {
            all_messages.push(MessageParam {
                role: "user".to_string(),
                content: vec![ContentBlock::Text(claude_api::types::TextBlock {
                    text: file_parts.join("\n\n"),
                    cache_control: None,
                    citations: Vec::new(),
                })],
            });
            // Need an assistant acknowledgment to maintain alternating roles
            all_messages.push(MessageParam {
                role: "assistant".to_string(),
                content: vec![ContentBlock::Text(claude_api::types::TextBlock {
                    text: "I've read the provided files.".to_string(),
                    cache_control: None,
                    citations: Vec::new(),
                })],
            });
        }
    }

    all_messages.push(MessageParam {
        role: "user".to_string(),
        content: vec![ContentBlock::Text(claude_api::types::TextBlock {
            text: prompt,
            cache_control: None,
            citations: Vec::new(),
        })],
    });

    // Print mode uses a single API call. max_tokens is the output budget.
    // --max-turns is enforced by the agent loop (REPL mode); in print mode
    // it caps at 1 turn by design.
    let max_tokens: u64 = 16_000;

    // If --json-schema is set, append JSON output instructions to the system prompt.
    let system_prompt = if let Some(ref schema) = cli.json_schema {
        format!(
            "{}\n\nIMPORTANT: You MUST respond with valid JSON that conforms to this JSON Schema:\n```json\n{}\n```\nDo not include any text outside the JSON object.",
            system_prompt, schema
        )
    } else {
        system_prompt
    };

    let request = MessagesRequestBuilder::new(model.as_str(), max_tokens)
        .system(SystemPrompt::Text(system_prompt))
        .messages(all_messages)
        .build();

    info!(model = %model, "sending request in print mode");

    // ── Dispatch by output format ───────────────────────────────
    match cli.output_format {
        OutputFormat::Text => stream_text(&client, &request).await,
        OutputFormat::Json => output_json(&client, &request).await,
        OutputFormat::StreamJson => stream_json(
            &client,
            &request,
            cli.include_partial_messages,
            cli.replay_user_messages,
        ).await,
    }
}

// ---------------------------------------------------------------------------
// Prompt resolution
// ---------------------------------------------------------------------------

/// Resolves the prompt from CLI arg or stdin.
///
/// When `--input-format stream-json` is active, reads newline-delimited JSON
/// objects from stdin. Each object should have `{"type":"human","content":"..."}`.
/// The content fields are concatenated into a single prompt string.
fn resolve_prompt(cli: &Cli) -> Result<String> {
    if let Some(ref p) = cli.prompt {
        return Ok(p.clone());
    }

    // Read from stdin if it is not a TTY.
    if atty_is_not_tty() {
        let mut buf = String::new();
        io::stdin()
            .read_to_string(&mut buf)
            .context("failed to read prompt from stdin")?;
        if buf.trim().is_empty() {
            bail!("no prompt provided (use positional arg or pipe via stdin)");
        }

        // --input-format stream-json: parse NDJSON
        if cli.input_format == Some(crate::cli::InputFormat::StreamJson) {
            let mut parts = Vec::new();
            for line in buf.lines() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                if let Ok(obj) = serde_json::from_str::<serde_json::Value>(line) {
                    if let Some(content) = obj.get("content").and_then(|c| c.as_str()) {
                        parts.push(content.to_string());
                    }
                }
            }
            if parts.is_empty() {
                bail!("no valid messages found in stream-json input");
            }
            return Ok(parts.join("\n"));
        }

        return Ok(buf);
    }

    bail!("no prompt provided. Usage: claude -p \"your prompt here\"");
}

/// Returns `true` when stdin is NOT a terminal (i.e. data is being piped in).
fn atty_is_not_tty() -> bool {
    !std::io::IsTerminal::is_terminal(&io::stdin())
}

// ---------------------------------------------------------------------------
// Output modes
// ---------------------------------------------------------------------------

/// Stream plain text to stdout, printing each delta as it arrives.
///
/// Uses the SSE streaming API so text appears incrementally rather than
/// waiting for the full response.
async fn stream_text(
    client: &AnthropicClient,
    request: &claude_api::request::MessagesRequest,
) -> Result<()> {
    let mut stream = client
        .messages_stream(request)
        .await
        .context("failed to start streaming request")?;

    let stdout = io::stdout();
    let mut out = stdout.lock();

    while let Some(event_result) = stream.next().await {
        let event = event_result.context("stream error")?;
        match &event {
            StreamEvent::ContentBlockDelta {
                delta: Delta::TextDelta { text },
                ..
            } => {
                write!(out, "{text}").context("failed to write to stdout")?;
                out.flush().context("failed to flush stdout")?;
            }
            StreamEvent::MessageStop => {
                writeln!(out).context("failed to write newline to stdout")?;
            }
            _ => {}
        }
    }

    Ok(())
}

/// Collect the full response and output as a single JSON object.
async fn output_json(
    client: &AnthropicClient,
    request: &claude_api::request::MessagesRequest,
) -> Result<()> {
    let (message, _events) = client
        .messages_collect(request)
        .await
        .context("API request failed")?;

    let json = serde_json::to_string_pretty(&message)
        .context("failed to serialize response")?;
    println!("{json}");
    Ok(())
}

/// Stream newline-delimited JSON objects as events arrive.
///
/// Each SSE event is serialized as a single JSON line and flushed immediately,
/// so downstream consumers can process events incrementally.
async fn stream_json(
    client: &AnthropicClient,
    request: &claude_api::request::MessagesRequest,
    include_partial: bool,
    replay_user: bool,
) -> Result<()> {
    let mut stream = client
        .messages_stream(request)
        .await
        .context("failed to start streaming request")?;

    let stdout = io::stdout();
    let mut out = stdout.lock();

    // --replay-user-messages: echo the user messages before streaming
    if replay_user {
        for msg in &request.messages {
            let user_event = serde_json::json!({
                "type": "user_message",
                "message": msg,
            });
            let json = serde_json::to_string(&user_event)?;
            writeln!(out, "{json}").context("failed to write to stdout")?;
        }
        out.flush()?;
    }

    while let Some(event_result) = stream.next().await {
        let event = event_result.context("stream error")?;

        // --include-partial-messages: emit all events including content_block_delta
        // Without it, skip partial delta events and only emit complete blocks.
        if !include_partial {
            if let claude_api::StreamEvent::ContentBlockDelta { .. } = &event {
                continue;
            }
        }

        let json = serde_json::to_string(&event)
            .context("failed to serialize stream event")?;
        writeln!(out, "{json}").context("failed to write to stdout")?;
        out.flush().context("failed to flush stdout")?;
    }

    Ok(())
}
