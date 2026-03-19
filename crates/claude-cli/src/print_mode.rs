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

    let client = AnthropicClient::new(ClientConfig {
        api_key: auth.token.clone(),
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
        let proj_dir = claude_config::dirs::project_dir(&cwd);
        let memory_dir = claude_config::dirs::project_memory_dir(&proj_dir);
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
            fork_context: None,
            memory_dir: memory_dir.display().to_string(),
            memory_file_exists,
            skill_descriptions: vec![],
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
        sp
    };

    // ── Build request ───────────────────────────────────────────
    let request = MessagesRequestBuilder::new(model.as_str(), 16_000)
        .system(SystemPrompt::Text(system_prompt))
        .message(MessageParam {
            role: "user".to_string(),
            content: vec![ContentBlock::Text(claude_api::types::TextBlock {
                text: prompt,
                cache_control: None,
                citations: Vec::new(),
            })],
        })
        .build();

    info!(model = %model, "sending request in print mode");

    // ── Dispatch by output format ───────────────────────────────
    match cli.output_format {
        OutputFormat::Text => stream_text(&client, &request).await,
        OutputFormat::Json => output_json(&client, &request).await,
        OutputFormat::StreamJson => stream_json(&client, &request).await,
    }
}

// ---------------------------------------------------------------------------
// Prompt resolution
// ---------------------------------------------------------------------------

/// Resolves the prompt from CLI arg or stdin.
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
) -> Result<()> {
    let mut stream = client
        .messages_stream(request)
        .await
        .context("failed to start streaming request")?;

    let stdout = io::stdout();
    let mut out = stdout.lock();

    while let Some(event_result) = stream.next().await {
        let event = event_result.context("stream error")?;
        let json = serde_json::to_string(&event)
            .context("failed to serialize stream event")?;
        writeln!(out, "{json}").context("failed to write to stdout")?;
        out.flush().context("failed to flush stdout")?;
    }

    Ok(())
}
