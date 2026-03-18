//! CLI argument parsing and top-level dispatch.
//!
//! Uses `clap` derive to mirror every flag and subcommand from Claude Code.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use clap::{Parser, Subcommand, ValueEnum};
use tracing_subscriber::EnvFilter;

use crate::commands;
use crate::print_mode;
use crate::repl;
use crate::remote_viewer;

// ---------------------------------------------------------------------------
// Output format
// ---------------------------------------------------------------------------

/// Output format for non-interactive (--print) mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Plain text (default).
    Text,
    /// A single JSON object after completion.
    Json,
    /// Newline-delimited JSON objects streamed as they arrive.
    StreamJson,
}

// ---------------------------------------------------------------------------
// Permission mode (CLI-level enum, maps to claude_permissions::PermissionMode)
// ---------------------------------------------------------------------------

/// Permission mode controlling tool approval behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliPermissionMode {
    Default,
    Plan,
    Auto,
    AcceptEdits,
    DontAsk,
}

impl CliPermissionMode {
    /// Convert to the permissions-crate enum.
    pub fn to_permission_mode(self) -> claude_permissions::PermissionMode {
        match self {
            Self::Default => claude_permissions::PermissionMode::Default,
            Self::Plan => claude_permissions::PermissionMode::Plan,
            Self::Auto => claude_permissions::PermissionMode::Auto,
            Self::AcceptEdits => claude_permissions::PermissionMode::AcceptEdits,
            Self::DontAsk => claude_permissions::PermissionMode::DontAsk,
        }
    }
}

// ---------------------------------------------------------------------------
// Subcommands
// ---------------------------------------------------------------------------

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Manage MCP servers (list, add, remove).
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
    /// View or modify configuration settings.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Authenticate with Anthropic via OAuth (creates an API key).
    Login,
    /// Log out and remove stored credentials.
    Logout,
    /// Check for updates to Claude Code.
    Update,
    /// Print version information.
    Version,
    /// Run the WebSocket relay server (standalone mode).
    Relay {
        /// Path to a relay config file (default: ~/.claude/relay.toml).
        #[arg(long = "config", value_name = "PATH")]
        config: Option<std::path::PathBuf>,
    },
    /// Replay a recorded remote session in the TUI.
    Replay {
        /// Session ID to replay.
        session_id: String,
        /// Playback speed multiplier (default: 1.0).
        #[arg(long = "speed", default_value = "1.0")]
        speed: f32,
    },
    /// Start an A2A (Agent-to-Agent) protocol server.
    A2a {
        /// Port to listen on (default: 8080).
        #[arg(long, short = 'p')]
        port: Option<u16>,
        /// Host address to bind (default: 127.0.0.1).
        #[arg(long)]
        host: Option<String>,
        /// Path to a2a.toml config file.
        #[arg(long)]
        config: Option<std::path::PathBuf>,
    },
    /// Start an AG-UI SSE server (Dioxus / assistant-ui compatible).
    AgUi {
        /// Port to listen on (default: 8081).
        #[arg(long, short = 'p')]
        port: Option<u16>,
        /// Host address to bind (default: 127.0.0.1).
        #[arg(long)]
        host: Option<String>,
        /// Path to ag_ui.toml config file.
        #[arg(long)]
        config: Option<std::path::PathBuf>,
    },
}

/// Sub-actions for `claude mcp`.
#[derive(Debug, Subcommand)]
pub enum McpAction {
    /// List configured MCP servers.
    List,
    /// Add a new MCP server.
    Add {
        /// Server name.
        name: String,
        /// Command to launch the server (stdio transport).
        #[arg(long)]
        command: Option<String>,
        /// URL for SSE transport.
        #[arg(long)]
        url: Option<String>,
        /// Additional environment variables (KEY=VALUE).
        #[arg(long = "env", value_name = "KEY=VALUE")]
        env_vars: Vec<String>,
        /// Scope: user or project.
        #[arg(long, default_value = "user")]
        scope: String,
    },
    /// Remove an MCP server.
    Remove {
        /// Server name to remove.
        name: String,
    },
    /// Run Claude Code as an MCP server.
    Serve,
}

/// Sub-actions for `claude config`.
#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Display the current (merged) configuration.
    Show,
    /// Get a single setting value.
    Get {
        /// The setting key (dot-separated path, e.g. `theme`).
        key: String,
    },
    /// Set a single setting value.
    Set {
        /// The setting key.
        key: String,
        /// The value to set (parsed as JSON if possible, otherwise string).
        value: String,
    },
    /// List all settings files and their tiers.
    ListFiles,
}

// ---------------------------------------------------------------------------
// Top-level CLI struct
// ---------------------------------------------------------------------------

/// Claude Code (Rust) — an agentic coding assistant powered by Claude.
#[derive(Parser, Debug)]
#[command(
    name = "clauderust",
    version,
    about = "Claude Code (Rust) — an agentic coding assistant",
    long_about = None
)]
pub struct Cli {
    /// Initial prompt to send (starts a conversation immediately).
    pub prompt: Option<String>,

    /// Model to use for the conversation.
    #[arg(short = 'm', long = "model", env = "CC_MODEL")]
    pub model: Option<String>,

    /// Run in non-interactive (print) mode: send a single prompt and print the
    /// response to stdout, then exit.
    #[arg(short = 'p', long = "print")]
    pub print: bool,

    /// Resume an existing session by ID.
    #[arg(long = "resume", value_name = "SESSION_ID")]
    pub resume: Option<String>,

    /// Continue the most recent session.
    #[arg(long = "continue", alias = "c")]
    pub continue_session: bool,

    /// Override the system prompt entirely.
    #[arg(long = "system-prompt", value_name = "TEXT")]
    pub system_prompt: Option<String>,

    /// Read the system prompt from a file.
    #[arg(long = "system-prompt-file", value_name = "PATH")]
    pub system_prompt_file: Option<PathBuf>,

    /// Append additional text after the generated system prompt.
    #[arg(long = "append-system-prompt", value_name = "TEXT")]
    pub append_system_prompt: Option<String>,

    /// Fork an existing session (creates a new session ID, inherits messages).
    #[arg(long = "fork", value_name = "SESSION_ID")]
    pub fork: Option<String>,

    /// Create a remote session.
    #[arg(long = "remote")]
    pub remote: bool,

    /// Human-readable name for a remote session.
    #[arg(long = "session-name", value_name = "NAME")]
    pub session_name: Option<String>,

    /// Join a remote session in read-only (viewer-only) mode.
    #[arg(long = "readonly")]
    pub readonly: bool,

    /// Join a remote session by ID.
    #[arg(long = "teleport", value_name = "SESSION_ID")]
    pub teleport: Option<String>,

    /// Run in tmux mode.
    #[arg(long = "tmux")]
    pub tmux: bool,

    /// Permission mode for tool execution.
    #[arg(long = "permission-mode", value_name = "MODE")]
    pub permission_mode: Option<CliPermissionMode>,

    /// Skip all permission checks (dangerous!). Requires
    /// `CLAUDE_BYPASS_PERMISSIONS=1`.
    #[arg(long = "dangerously-skip-permissions")]
    pub dangerously_skip_permissions: bool,

    /// Enable verbose / debug logging.
    #[arg(short = 'v', long = "verbose")]
    pub verbose: bool,

    /// Maximum number of agent turns before stopping (print mode).
    #[arg(long = "max-turns", value_name = "N")]
    pub max_turns: Option<u32>,

    /// Output format for non-interactive mode.
    #[arg(long = "output-format", value_name = "FORMAT", default_value = "text")]
    pub output_format: OutputFormat,

    /// Subcommand (mcp, config, update, version).
    #[command(subcommand)]
    pub command: Option<Command>,
}

// ---------------------------------------------------------------------------
// Entrypoint
// ---------------------------------------------------------------------------

/// Main entrypoint: parse CLI args, initialise logging, and dispatch.
pub async fn run() -> Result<()> {
    let cli = Cli::parse();

    // ── Logging ────────────────────────────────────────────────
    // In interactive TUI mode, redirect logs to a file so they don't corrupt
    // the raw-terminal ratatui display. In print/subcommand mode, keep stderr.
    let tui_mode = cli.command.is_none() && !cli.print;
    init_tracing(cli.verbose, tui_mode);

    tracing::debug!(?cli, "parsed CLI arguments");

    // ── Subcommands ────────────────────────────────────────────
    if let Some(cmd) = &cli.command {
        return dispatch_subcommand(cmd).await;
    }

    // ── Resolve permission mode (needed before teleport WS check) ──
    let permission_mode = resolve_permission_mode(&cli);

    // ── --teleport [SESSION_ID or ws://...]: remote viewer or local fork ─
    //
    // If the value starts with ws:// or wss://, connect to a remote relay.
    // Otherwise behaves like --fork: load messages from an existing session.
    if let Some(ref teleport_val) = cli.teleport.clone() {
        if teleport_val.starts_with("ws://") || teleport_val.starts_with("wss://") {
            let ws_url = teleport_val.clone();

            // Extract auth token from ?token= query param (ws_url is passed
            // to RemoteViewerConfig which parses http_base and session_id itself).
            let token = ws_url
                .split('?')
                .nth(1)
                .and_then(|q| {
                    q.split('&').find_map(|p| {
                        let mut kv = p.splitn(2, '=');
                        let k = kv.next()?;
                        let v = kv.next()?;
                        if k == "token" { Some(v.to_string()) } else { None }
                    })
                });

            let viewer_config = remote_viewer::RemoteViewerConfig {
                ws_url,
                auth_token: token,
                readonly: cli.readonly,
                session_name: cli.session_name.clone(),
            };
            return remote_viewer::run(viewer_config).await;
        }
    }

    // ── --teleport [SESSION_ID]: resume / fork a previous session ─
    //
    // Behaves like --fork: if a session ID is given, load that session's
    // messages and continue.  If no ID is given, list the 10 most-recent
    // sessions from the project store and let the user pick one.
    let cli = if let Some(ref session_id) = cli.teleport.clone() {
        if session_id.is_empty() {
            // No session ID supplied — pick the most-recent session.
            match pick_recent_session() {
                Some(id) => {
                    eprintln!("Teleporting to session {id}…");
                    let mut patched = cli;
                    patched.fork = Some(id);
                    patched.teleport = None;
                    patched
                }
                None => {
                    eprintln!("No previous sessions found. Starting a new session.");
                    let mut patched = cli;
                    patched.teleport = None;
                    patched
                }
            }
        } else {
            eprintln!("Teleporting to session {session_id}…");
            let mut patched = cli;
            patched.fork = Some(session_id.clone());
            patched.teleport = None;
            patched
        }
    } else {
        cli
    };

    // ── --tmux: re-launch inside a new tmux session/window ────────
    //
    // JS: --tmux requires --worktree and spawns the CLI in a tmux window.
    // Here: if not already inside tmux, re-exec the current process inside
    // a fresh `tmux new-session`.  If already in tmux, open a new window.
    if cli.tmux {
        relaunch_in_tmux()?;
        // relaunch_in_tmux either exec's (replacing this process) or returns
        // an error.  We only reach here if the exec failed above.
    }

    // ── Resolve system prompt from --system-prompt-file ──────────
    // If --system-prompt-file is given but --system-prompt is not,
    // read the file contents and use as the system prompt.
    let cli = resolve_system_prompt_file(cli)?;

    tracing::info!(%permission_mode, "effective permission mode");

    // ── Print mode vs interactive REPL ─────────────────────────
    if cli.print {
        print_mode::run(&cli, permission_mode).await
    } else {
        repl::run(&cli, permission_mode).await
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Initialise the `tracing-subscriber` with an env filter.
///
/// When `tui_mode` is true, logs are redirected to
/// `~/.claude/logs/clauderust.log` to prevent them from corrupting the
/// raw-terminal ratatui display.
fn init_tracing(verbose: bool, tui_mode: bool) {
    let default_level = if verbose { "debug" } else { "warn" };
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(default_level));

    if tui_mode {
        // Redirect to a log file so stderr stays clean for the TUI.
        let log_dir = claude_config::dirs::claude_dir().join("logs");
        let _ = std::fs::create_dir_all(&log_dir);
        let log_path = log_dir.join("clauderust.log");
        if let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_target(false)
                .with_writer(file)
                .compact()
                .init();
            return;
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .compact()
        .init();
}

/// Resolve the effective [`PermissionMode`] from CLI flags.
fn resolve_permission_mode(cli: &Cli) -> claude_permissions::PermissionMode {
    if cli.dangerously_skip_permissions {
        if std::env::var("CLAUDE_BYPASS_PERMISSIONS").as_deref() == Ok("1") {
            return claude_permissions::PermissionMode::BypassPermissions;
        }
        tracing::warn!(
            "--dangerously-skip-permissions requires CLAUDE_BYPASS_PERMISSIONS=1; ignoring"
        );
    }

    if let Some(mode) = cli.permission_mode {
        return mode.to_permission_mode();
    }

    claude_permissions::PermissionMode::Default
}

/// Dispatch a subcommand.
async fn dispatch_subcommand(cmd: &Command) -> Result<()> {
    match cmd {
        Command::Mcp { action } => commands::mcp::run(action).await,
        Command::Config { action } => commands::config::run(action).await,
        Command::Login => commands::login::run().await,
        Command::Logout => commands::login::logout().await,
        Command::Update => commands::update::run().await,
        Command::Version => {
            let version = env!("CARGO_PKG_VERSION");
            let model = claude_config::models::default_model();
            // BUILD_DATE is set via build.rs or falls back to "unknown".
            let build_date = option_env!("BUILD_DATE").unwrap_or("unknown");
            println!("claude {version} (claude-cli)");
            println!("build date: {build_date}");
            println!("default model: {model}");
            Ok(())
        }
        Command::Relay { config } => commands::relay::run(config.clone()).await,
        Command::Replay { session_id, speed } => {
            commands::replay::run(session_id.clone(), *speed).await
        }
        Command::A2a { port, host, config } => {
            commands::a2a::run(*port, host.clone(), config.clone()).await
        }
        Command::AgUi { port, host, config } => {
            commands::ag_ui::run(*port, host.clone(), config.clone()).await
        }
    }
}

// ---------------------------------------------------------------------------
// --teleport: session picker
// ---------------------------------------------------------------------------

/// Find the most-recently-modified session in the project store.
///
/// Scans `~/.claude/projects/<cwd-slug>/sessions/` for JSONL files and
/// returns the stem of the newest one (the session ID).
fn pick_recent_session() -> Option<String> {
    let cwd = std::env::current_dir().ok()?;
    let proj_dir = claude_config::dirs::project_dir(&cwd);
    let sessions_dir = proj_dir.join("sessions");

    let mut entries: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&sessions_dir)
        .ok()?
        .filter_map(|e| {
            let e = e.ok()?;
            let path = e.path();
            if path.extension()?.to_str()? == "jsonl" {
                let mtime = e.metadata().ok()?.modified().ok()?;
                let id = path.file_stem()?.to_string_lossy().to_string();
                Some((mtime, id))
            } else {
                None
            }
        })
        .collect();

    // Most-recent first.
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    entries.into_iter().next().map(|(_, id)| id)
}

// ---------------------------------------------------------------------------
// --tmux: re-exec inside tmux
// ---------------------------------------------------------------------------

/// Re-launch the current process inside a tmux session.
///
/// If `$TMUX` is set we are already inside tmux — open a new window instead.
/// The current process is replaced via `exec` (Unix) so this never returns on
/// success.
fn relaunch_in_tmux() -> Result<()> {
    // Check tmux is available.
    if std::process::Command::new("which")
        .arg("tmux")
        .output()
        .map(|o| !o.status.success())
        .unwrap_or(true)
    {
        anyhow::bail!(
            "--tmux: tmux is not installed.\n\
             Install with: brew install tmux  (macOS) | apt-get install tmux  (Linux)"
        );
    }

    // Build the command we want to run inside tmux: same binary, same args,
    // but without --tmux (to avoid infinite re-spawn).
    let exe = std::env::current_exe().context("cannot determine current executable")?;
    let args: Vec<String> = std::env::args()
        .skip(1) // skip argv[0]
        .filter(|a| a != "--tmux")
        .collect();

    let session_name = format!("claude-{}", std::process::id());

    if std::env::var("TMUX").is_ok() {
        // Already inside tmux: open a new window.
        let mut cmd = std::process::Command::new("tmux");
        cmd.arg("new-window")
            .arg("-n").arg("claude")
            .arg(exe.to_string_lossy().as_ref());
        for a in &args {
            cmd.arg(a);
        }
        cmd.status().context("tmux new-window failed")?;
    } else {
        // Not in tmux: create a new session and attach.
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new("tmux");
        cmd.arg("new-session")
            .arg("-s").arg(&session_name)
            .arg(exe.to_string_lossy().as_ref());
        for a in &args {
            cmd.arg(a);
        }
        // exec() replaces the current process.
        let err = cmd.exec();
        return Err(anyhow::anyhow!("tmux exec failed: {err}"));
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// --system-prompt-file
// ---------------------------------------------------------------------------

/// If `--system-prompt-file` is specified and `--system-prompt` is not,
/// read the file and set it as the system prompt.
fn resolve_system_prompt_file(mut cli: Cli) -> Result<Cli> {
    if cli.system_prompt.is_none() {
        if let Some(ref path) = cli.system_prompt_file {
            let contents = std::fs::read_to_string(path).with_context(|| {
                format!(
                    "failed to read system prompt file: {}",
                    path.display()
                )
            })?;
            cli.system_prompt = Some(contents);
        }
    }
    Ok(cli)
}
