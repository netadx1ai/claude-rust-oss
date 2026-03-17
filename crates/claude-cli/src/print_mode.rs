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
    let auth = resolve_auth().context("authentication required for print mode")?;
    // Prefer ANTHROPIC_BASE_URL env var, then settings, then default.
    let base_url = EnvVars::api_base_url()
        .or_else(|| settings.api_base_url.clone())
        .unwrap_or_else(|| "https://api.anthropic.com".to_string());
    debug!(base_url = %base_url, "resolved API base URL");
    let client = AnthropicClient::new(ClientConfig {
        api_key: auth.header_value(),
        base_url,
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
    // Note: --system-prompt-file is resolved earlier in cli.rs into
    // cli.system_prompt, so we only need to check system_prompt here.
    let mut system_prompt = cli
        .system_prompt
        .clone()
        .unwrap_or_default();

    // Append additional text after the system prompt if requested.
    if let Some(ref append) = cli.append_system_prompt {
        if !system_prompt.is_empty() {
            system_prompt.push('\n');
        }
        system_prompt.push_str(append);
    }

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
