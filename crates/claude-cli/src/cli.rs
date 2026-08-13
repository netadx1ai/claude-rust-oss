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

/// MCP transport type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum McpTransportType {
    Stdio,
    Sse,
    Http,
}

/// Settings scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SettingsScope {
    Local,
    User,
    Project,
}

/// Model effort level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum EffortLevel {
    Low,
    Medium,
    High,
    Max,
}

/// Input format for print mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum InputFormat {
    Text,
    StreamJson,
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
    /// Start an ACP (Agent Client Protocol) server for SaaS deployment.
    Acp {
        /// Port to listen on (default: 8082).
        #[arg(long, short = 'p')]
        port: Option<u16>,
        /// Host address to bind (default: 0.0.0.0).
        #[arg(long)]
        host: Option<String>,
        /// Path to acp.toml config file.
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
    /// Check the health of your Claude Code installation.
    Doctor,
    /// List configured agents.
    Agents,
    /// Inspect or configure auto-mode classifier settings.
    #[command(name = "auto-mode")]
    AutoMode,
    /// Manage plugins (list, add, remove).
    #[command(name = "plugin", alias = "plugins")]
    Plugin {
        #[command(subcommand)]
        action: Option<PluginAction>,
    },
}

/// Sub-actions for `claude mcp`.
#[derive(Debug, Subcommand)]
pub enum McpAction {
    /// List configured MCP servers.
    List,
    /// Add an MCP server. Examples:
    ///   claude mcp add my-server -- npx my-mcp-server
    ///   claude mcp add --transport http sentry https://mcp.sentry.dev/mcp
    ///   claude mcp add -e API_KEY=xxx my-server -- npx my-mcp-server
    Add {
        /// Server name.
        name: String,
        /// Command or URL (positional, JS-compatible).
        #[arg(value_name = "COMMAND_OR_URL")]
        command_or_url: Option<String>,
        /// Additional command arguments (after --).
        #[arg(trailing_var_arg = true, value_name = "ARGS")]
        args: Vec<String>,
        /// Transport type: stdio (default), sse, http.
        #[arg(short = 't', long = "transport", default_value = "stdio")]
        transport: String,
        /// Environment variables (e.g. -e KEY=value).
        #[arg(short = 'e', long = "env", value_name = "KEY=VALUE")]
        env_vars: Vec<String>,
        /// Scope: local (default), user, or project.
        #[arg(short = 's', long = "scope", default_value = "local")]
        scope: String,
        /// Command to launch the server (legacy --command flag, overrides positional).
        #[arg(long = "command", hide = true)]
        command_legacy: Option<String>,
        /// URL for SSE/HTTP transport (legacy --url flag, overrides positional).
        #[arg(long = "url", hide = true)]
        url_legacy: Option<String>,
    },
    /// Add an MCP server with a raw JSON config string.
    #[command(name = "add-json")]
    AddJson {
        /// Server name.
        name: String,
        /// JSON config string.
        json: String,
    },
    /// Get details about an MCP server.
    Get {
        /// Server name.
        name: String,
    },
    /// Remove an MCP server.
    Remove {
        /// Server name to remove.
        name: String,
        /// Scope to remove from.
        #[arg(short = 's', long = "scope")]
        scope: Option<String>,
    },
    /// Run Claude Code as an MCP server.
    Serve,
    /// Import MCP servers from Claude Desktop configuration.
    #[command(name = "add-from-claude-desktop")]
    AddFromClaudeDesktop,
    /// Reset project-approved/rejected MCP server choices.
    #[command(name = "reset-project-choices")]
    ResetProjectChoices,
}

/// Sub-actions for `claude plugin`.
#[derive(Debug, Subcommand)]
pub enum PluginAction {
    /// List installed plugins.
    List,
    /// Add a plugin.
    Add {
        /// Plugin name or path.
        name: String,
    },
    /// Remove a plugin.
    Remove {
        /// Plugin name.
        name: String,
    },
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
    #[arg(short = 'm', long = "model")]
    pub model: Option<String>,

    /// Run in non-interactive (print) mode: send a single prompt and print the
    /// response to stdout, then exit.
    #[arg(short = 'p', long = "print")]
    pub print: bool,

    /// Resume an existing session by ID, or open interactive picker.
    #[arg(short = 'r', long = "resume", value_name = "SESSION_ID")]
    pub resume: Option<String>,

    /// Continue the most recent session.
    #[arg(short = 'c', long = "continue")]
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

    /// Human-readable name for a remote session (legacy, prefer --name).
    #[arg(long = "session-name", value_name = "NAME", hide = true)]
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
    #[arg(long = "verbose")]
    pub verbose: bool,

    /// Maximum number of agent turns before stopping (print mode).
    #[arg(long = "max-turns", value_name = "N")]
    pub max_turns: Option<u32>,

    /// Output format for non-interactive mode.
    #[arg(long = "output-format", value_name = "FORMAT", default_value = "text")]
    pub output_format: OutputFormat,

    /// Add a directory to the allowed paths for tool execution.
    #[arg(long = "add-dir", value_name = "PATH")]
    pub add_dir: Vec<std::path::PathBuf>,

    /// Inline JSON settings (legacy, prefer --settings with JSON string).
    #[arg(long = "settings-inline", value_name = "JSON", hide = true)]
    pub settings_inline: Option<String>,

    /// Run in background mode (sub-agent style, no interactive TUI).
    #[arg(long = "background")]
    pub background: bool,

    /// Isolation mode for execution (e.g. "worktree" for git worktree isolation).
    #[arg(long = "isolation", value_name = "MODE")]
    pub isolation: Option<String>,

    /// Allowed tools (comma or space-separated, e.g. "Bash(git:*) Edit").
    #[arg(long = "allowed-tools", alias = "allowedTools", value_name = "TOOLS", num_args = 1..)]
    pub allowed_tools: Vec<String>,

    /// Disallowed tools (comma or space-separated, e.g. "Bash(rm:*) Write").
    #[arg(long = "disallowed-tools", alias = "disallowedTools", value_name = "TOOLS", num_args = 1..)]
    pub disallowed_tools: Vec<String>,

    /// Effort level for the session.
    #[arg(long = "effort", value_name = "LEVEL")]
    pub effort: Option<EffortLevel>,

    /// Input format (only with --print).
    #[arg(long = "input-format", value_name = "FORMAT")]
    pub input_format: Option<InputFormat>,

    /// Load MCP servers from JSON files or strings (space-separated).
    #[arg(long = "mcp-config", value_name = "CONFIGS", num_args = 1..)]
    pub mcp_config: Vec<String>,

    /// Use a specific session ID for the conversation.
    #[arg(long = "session-id", value_name = "UUID")]
    pub session_id: Option<String>,

    /// Path to a settings JSON file or a JSON string (replaces --settings-inline).
    #[arg(long = "settings", value_name = "FILE_OR_JSON")]
    pub settings: Option<String>,

    /// Create a git worktree for this session (optionally specify a name).
    #[arg(short = 'w', long = "worktree", value_name = "NAME")]
    pub worktree: Option<Option<String>>,

    /// Enable automatic fallback to specified model when overloaded (--print only).
    #[arg(long = "fallback-model", value_name = "MODEL")]
    pub fallback_model: Option<String>,

    /// Maximum dollar amount for API calls (--print only).
    #[arg(long = "max-budget-usd", value_name = "AMOUNT")]
    pub max_budget_usd: Option<f64>,

    /// JSON Schema for structured output validation.
    #[arg(long = "json-schema", value_name = "SCHEMA")]
    pub json_schema: Option<String>,

    /// Debug mode with optional category filter (e.g. "api,hooks").
    #[arg(short = 'd', long = "debug", value_name = "FILTER")]
    pub debug: Option<Option<String>>,

    /// Display name for this session.
    #[arg(short = 'n', long = "name", value_name = "NAME")]
    pub name: Option<String>,

    /// Disable session persistence (--print only).
    #[arg(long = "no-session-persistence")]
    pub no_session_persistence: bool,

    /// Agent for the current session (overrides the 'agent' setting).
    #[arg(long = "agent", value_name = "AGENT")]
    pub agent: Option<String>,

    /// Specify available tools from the built-in set. "" disables all, "default" uses all.
    #[arg(long = "tools", value_name = "TOOLS", num_args = 1..)]
    pub tools: Vec<String>,

    /// Resume a session linked to a PR by number/URL.
    #[arg(long = "from-pr", value_name = "PR")]
    pub from_pr: Option<String>,

    /// Minimal mode: skip hooks, LSP, plugins at startup.
    #[arg(long = "bare")]
    pub bare: bool,

    /// Enable brief (concise) mode from CLI.
    #[arg(long = "brief")]
    pub brief: bool,

    /// Beta API feature headers (comma-separated).
    #[arg(long = "betas", value_name = "BETAS")]
    pub betas: Option<String>,

    /// Write debug logs to a file instead of stderr.
    #[arg(long = "debug-file", value_name = "PATH")]
    pub debug_file: Option<PathBuf>,

    /// Disable all slash commands / skills.
    #[arg(long = "disable-slash-commands")]
    pub disable_slash_commands: bool,

    /// Create a new session ID when combined with --resume (fork on resume).
    #[arg(long = "fork-session")]
    pub fork_session: bool,

    /// File resources to download/read at startup (comma-separated specs).
    #[arg(long = "file", value_name = "SPECS")]
    pub file: Vec<String>,

    /// Stream partial content chunks in stream-json output format.
    #[arg(long = "include-partial-messages")]
    pub include_partial_messages: bool,

    /// Echo user messages in stream-json output format.
    #[arg(long = "replay-user-messages")]
    pub replay_user_messages: bool,

    /// Only use MCP servers from --mcp-config (ignore settings).
    #[arg(long = "strict-mcp-config")]
    pub strict_mcp_config: bool,

    /// Inline agent JSON definitions for the session.
    #[arg(long = "agents", value_name = "JSON", hide = true)]
    pub agents_json: Option<String>,

    /// Enable --dangerously-skip-permissions as an option (without requiring it).
    #[arg(long = "allow-dangerously-skip-permissions", hide = true)]
    pub allow_dangerously_skip_permissions: bool,

    /// Enable Chrome DevTools integration.
    #[arg(long = "chrome", hide = true)]
    pub chrome: bool,

    /// Disable Chrome DevTools integration.
    #[arg(long = "no-chrome", hide = true)]
    pub no_chrome: bool,

    /// MCP servers whose channel notifications register this session.
    #[arg(long = "channels", num_args = 1.., hide = true)]
    pub channels: Option<Vec<String>>,

    /// Load channel servers not on the approved allowlist. Dev only.
    #[arg(long = "dangerously-load-development-channels", num_args = 1.., hide = true)]
    pub dangerously_load_development_channels: Option<Vec<String>>,

    /// Auto-connect to IDE integration.
    #[arg(long = "ide", hide = true)]
    pub ide: bool,

    /// Override plugin directory paths (comma-separated).
    #[arg(long = "plugin-dir", value_name = "PATHS", hide = true)]
    pub plugin_dir: Vec<PathBuf>,

    /// Limit which settings tiers are loaded (comma-separated: user,project,local,flag,managed).
    #[arg(long = "setting-sources", value_name = "SOURCES", hide = true)]
    pub setting_sources: Option<String>,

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

    // ── Early settings load ───────────────────────────────────
    // Load merged settings before tracing init so that `settings.verbose`
    // can influence the log level even when --verbose isn't passed on the CLI.
    let cwd_early = std::env::current_dir().unwrap_or_default();
    let early_settings = claude_config::settings::SettingsManager::load(&cwd_early)
        .ok()
        .map(|m| m.merged);
    let settings_verbose = early_settings
        .as_ref()
        .and_then(|s| s.verbose)
        .unwrap_or(false);

    // ── Logging ────────────────────────────────────────────────
    // In interactive TUI mode, redirect logs to a file so they don't corrupt
    // the raw-terminal ratatui display. In print/subcommand mode, keep stderr.
    // Verbose is enabled if either the CLI flag or settings.verbose is true.
    let tui_mode = cli.command.is_none() && !cli.print;
    init_tracing(cli.verbose || settings_verbose, tui_mode, cli.debug_file.as_deref());

    tracing::debug!(?cli, "parsed CLI arguments");

    // ── Subcommands ────────────────────────────────────────────
    if let Some(cmd) = &cli.command {
        return dispatch_subcommand(cmd, &early_settings).await;
    }

    // ── Resolve permission mode (needed before teleport WS check) ──
    let permission_mode = resolve_permission_mode(&cli, &early_settings);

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

    // ── --continue / -c: resume the most recent session ────────
    let cli = if cli.continue_session && cli.resume.is_none() {
        match pick_recent_session() {
            Some(id) => {
                eprintln!("Continuing session {id}…");
                let mut patched = cli;
                patched.resume = Some(id);
                patched
            }
            None => {
                eprintln!("No previous sessions found. Starting a new session.");
                cli
            }
        }
    } else {
        cli
    };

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

    // ── --isolation worktree: set up a git worktree ────────────
    let worktree_dir: Option<std::path::PathBuf> = if cli.isolation.as_deref() == Some("worktree") {
        let cwd = std::env::current_dir().unwrap_or_default();
        let branch = format!("claude-isolation-{}", std::process::id());
        let wt_path = cwd.join(format!(".claude-worktree-{}", std::process::id()));
        let output = std::process::Command::new("git")
            .args(["worktree", "add", "-b", &branch, wt_path.to_str().unwrap_or(".")])
            .current_dir(&cwd)
            .output();
        match output {
            Ok(o) if o.status.success() => {
                tracing::info!("Created worktree at {}", wt_path.display());
                std::env::set_current_dir(&wt_path).ok();
                Some(wt_path)
            }
            Ok(o) => {
                tracing::warn!("Failed to create worktree: {}", String::from_utf8_lossy(&o.stderr));
                None
            }
            Err(e) => {
                tracing::warn!("Failed to run git worktree: {}", e);
                None
            }
        }
    } else {
        None
    };

    // ── Print mode vs interactive REPL ─────────────────────────
    // --background implies print mode (non-interactive, for sub-agent usage).
    let result = if cli.print || cli.background {
        print_mode::run(&cli, permission_mode).await
    } else {
        repl::run(&cli, permission_mode).await
    };

    // ── Clean up worktree ────────────────────────────────────────
    if let Some(wt_path) = worktree_dir {
        tracing::info!("Cleaning up worktree at {}", wt_path.display());
        let _ = std::process::Command::new("git")
            .args(["worktree", "remove", "--force", wt_path.to_str().unwrap_or(".")])
            .output();
    }

    result
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Initialise the `tracing-subscriber` with an env filter.
///
/// When `tui_mode` is true, logs are redirected to
/// `~/.claude/logs/clauderust.log` to prevent them from corrupting the
/// raw-terminal ratatui display.
fn init_tracing(verbose: bool, tui_mode: bool, debug_file: Option<&std::path::Path>) {
    let default_level = if verbose { "debug" } else { "warn" };
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(default_level));

    // --debug-file overrides all other log destinations.
    if let Some(path) = debug_file {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            tracing_subscriber::fmt()
                .with_env_filter(EnvFilter::new("debug"))
                .with_target(true)
                .with_writer(file)
                .init();
            return;
        }
    }

    if tui_mode {
        // Redirect to a log file so stderr stays clean for the TUI.
        let log_dir = claude_config::dirs::claude_dir().join("logs");
        if let Err(e) = std::fs::create_dir_all(&log_dir) {
            eprintln!("warning: failed to create log directory {}: {e}", log_dir.display());
        }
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

/// Resolve the effective [`PermissionMode`] from CLI flags and settings.
fn resolve_permission_mode(
    cli: &Cli,
    settings: &Option<claude_config::Settings>,
) -> claude_permissions::PermissionMode {
    if cli.dangerously_skip_permissions {
        // If skip_dangerous_mode_permission_prompt is true in settings,
        // bypass without requiring the CLAUDE_BYPASS_PERMISSIONS env var.
        let skip_prompt = settings
            .as_ref()
            .and_then(|s| s.skip_dangerous_mode_permission_prompt)
            .unwrap_or(false);
        if skip_prompt || std::env::var("CLAUDE_BYPASS_PERMISSIONS").as_deref() == Ok("1") {
            return claude_permissions::PermissionMode::BypassPermissions;
        }
        tracing::warn!(
            "--dangerously-skip-permissions requires CLAUDE_BYPASS_PERMISSIONS=1 or \
             skip_dangerous_mode_permission_prompt=true in settings; ignoring"
        );
    }

    if let Some(mode) = cli.permission_mode {
        return mode.to_permission_mode();
    }

    // If auto_accept_edits is set in settings (or CLAUDE_AUTO_ACCEPT env var),
    // use AcceptEdits mode so file edits are auto-approved.
    if settings
        .as_ref()
        .and_then(|s| s.auto_accept_edits)
        .unwrap_or(false)
    {
        return claude_permissions::PermissionMode::AcceptEdits;
    }

    claude_permissions::PermissionMode::Default
}

/// Dispatch a subcommand.
async fn dispatch_subcommand(
    cmd: &Command,
    settings: &Option<claude_config::Settings>,
) -> Result<()> {
    match cmd {
        Command::Mcp { action } => commands::mcp::run(action).await,
        Command::Config { action } => commands::config::run(action).await,
        Command::Login => commands::login::run().await,
        Command::Logout => commands::login::logout().await,
        Command::Update => {
            // Respect the auto_update_enabled setting.
            let updates_disabled = settings
                .as_ref()
                .and_then(|s| s.auto_update_enabled)
                .map(|enabled| !enabled)
                .unwrap_or(false);
            if updates_disabled {
                println!("Auto-updates disabled in settings.");
                return Ok(());
            }
            commands::update::run().await
        }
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
        Command::Acp { port, host, config } => {
            commands::acp::run(*port, host.clone(), config.clone()).await
        }
        Command::AgUi { port, host, config } => {
            commands::ag_ui::run(*port, host.clone(), config.clone()).await
        }
        Command::Doctor => {
            let version = env!("CARGO_PKG_VERSION");
            let model = claude_config::models::default_model();
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "(unknown)".into());
            let os = std::env::consts::OS;
            let arch = std::env::consts::ARCH;
            let cwd = std::env::current_dir().unwrap_or_default();

            println!("Claude Code Doctor");
            println!("==================");
            println!("Version:  {version}");
            println!("Model:    {model}");
            println!("OS:       {os} ({arch})");
            println!("Shell:    {shell}");
            println!("CWD:      {}", cwd.display());
            println!();

            // Check auth
            let auth_ok = claude_config::auth::resolve_auth().await.is_ok();
            println!("Auth:     {}", if auth_ok { "OK" } else { "MISSING (set ANTHROPIC_API_KEY or run `claude login`)" });

            // Check git
            let git_ok = std::process::Command::new("git").arg("--version").output().map(|o| o.status.success()).unwrap_or(false);
            println!("Git:      {}", if git_ok { "OK" } else { "NOT FOUND" });

            // Check MCP
            let mcp_count = claude_config::settings::SettingsManager::load(&cwd)
                .map(|m| m.merged.mcp_servers.as_ref().map(|s| s.len()).unwrap_or(0))
                .unwrap_or(0);
            println!("MCP:      {} server(s) configured", mcp_count);

            // Check settings files
            let settings_path = claude_config::dirs::settings_file();
            println!("Settings: {}", if settings_path.exists() { "OK" } else { "no user settings file" });

            println!();
            if auth_ok && git_ok {
                println!("All checks passed.");
            } else {
                println!("Some checks failed — see above.");
            }
            Ok(())
        }
        Command::Agents => {
            // List custom agent definitions from .claude/agents/
            let cwd = std::env::current_dir().unwrap_or_default();
            let agents_dir = cwd.join(".claude").join("agents");
            if agents_dir.is_dir() {
                let mut found = false;
                if let Ok(entries) = std::fs::read_dir(&agents_dir) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.extension().map(|e| e == "md" || e == "yml" || e == "yaml").unwrap_or(false) {
                            let name = path.file_stem().unwrap_or_default().to_string_lossy();
                            println!("  {}", name);
                            found = true;
                        }
                    }
                }
                if !found {
                    println!("No agents configured. Add .md or .yml files to .claude/agents/");
                }
            } else {
                println!("No agents directory found. Create .claude/agents/ to define custom agents.");
            }
            Ok(())
        }
        Command::AutoMode => {
            println!("Auto-mode classifier configuration:");
            println!("  Safe tools (auto-approved): Read, Glob, Grep, ListFiles, WebSearch");
            println!("  Always escalate: Bash");
            println!("  All other tools: LLM classification (2-stage pipeline)");
            println!("  Stage 1: Fast check (~256 tokens)");
            println!("  Stage 2: Deep analysis (~4096 tokens, chain-of-thought)");
            Ok(())
        }
        Command::Plugin { action } => {
            match action {
                Some(PluginAction::List) | None => {
                    let mut pm = claude_config::PluginManager::new();
                    let _ = pm.discover_plugins().await;
                    let plugins = pm.list_plugins();
                    if plugins.is_empty() {
                        println!("No plugins installed.");
                        println!("Add plugins to ~/.claude/plugins/ (each as a subdirectory with plugin.json)");
                    } else {
                        for p in plugins {
                            let status = if p.enabled { "enabled" } else { "disabled" };
                            println!("  {} ({})", p.name, status);
                        }
                    }
                }
                Some(PluginAction::Add { name }) => {
                    let user_path = claude_config::dirs::settings_file();
                    let mut user_obj: serde_json::Value = if user_path.exists() {
                        serde_json::from_str(&std::fs::read_to_string(&user_path)?)?
                    } else {
                        serde_json::json!({})
                    };
                    let plugins = user_obj.as_object_mut().unwrap()
                        .entry("plugins").or_insert_with(|| serde_json::json!([]))
                        .as_array_mut().unwrap();
                    if plugins.iter().any(|p| p.as_str() == Some(&name)) {
                        println!("Plugin {} already in settings.", name);
                    } else {
                        plugins.push(serde_json::json!(name));
                        std::fs::write(&user_path, serde_json::to_string_pretty(&user_obj)?)?;
                        println!("Added plugin: {}", name);
                    }
                }
                Some(PluginAction::Remove { name }) => {
                    let user_path = claude_config::dirs::settings_file();
                    if !user_path.exists() {
                        println!("No user settings file. Nothing to remove.");
                    } else {
                        let mut user_obj: serde_json::Value =
                            serde_json::from_str(&std::fs::read_to_string(&user_path)?)?;
                        if let Some(plugins) = user_obj.get_mut("plugins").and_then(|p| p.as_array_mut()) {
                            let before = plugins.len();
                            plugins.retain(|p| p.as_str() != Some(&name));
                            if plugins.len() < before {
                                std::fs::write(&user_path, serde_json::to_string_pretty(&user_obj)?)?;
                                println!("Removed plugin: {}", name);
                            } else {
                                println!("Plugin {} not found in settings.", name);
                            }
                        } else {
                            println!("No plugins array in settings.");
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

// ---------------------------------------------------------------------------
// --teleport: session picker
// ---------------------------------------------------------------------------

/// Show an interactive session picker if the terminal is a tty, otherwise
/// return the most recently active session.
///
/// Lists sessions from `~/.claude/projects/<cwd-slug>/sessions/` using
/// `SessionStore::list_sessions` and displays a numbered menu on stderr.
fn pick_recent_session() -> Option<String> {
    use std::io::{IsTerminal, Write};

    let cwd = std::env::current_dir().ok()?;
    let proj_dir = claude_config::dirs::project_dir(&cwd);
    let sessions_dir = proj_dir.join("sessions");

    let sessions = claude_config::session::SessionStore::list_sessions(&sessions_dir).ok()?;
    if sessions.is_empty() {
        return None;
    }

    // Non-interactive: just return the most recent session.
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Some(sessions[0].session_id.clone());
    }

    // Show at most 10 sessions.
    let display_count = sessions.len().min(10);
    let now = chrono::Utc::now();

    eprintln!("\nRecent sessions:");
    for (i, meta) in sessions[..display_count].iter().enumerate() {
        let id_short = if meta.session_id.len() > 8 {
            &meta.session_id[..8]
        } else {
            &meta.session_id
        };

        let name_display = match &meta.summary {
            Some(s) if !s.is_empty() => format!("\"{}\"", truncate_str(s, 30)),
            _ => "(unnamed)".to_string(),
        };

        let age = format_relative_time(now, meta.last_active_at);

        eprintln!(
            "  {:>2}. {}  {:<34} {:>4} messages  {}",
            i + 1,
            id_short,
            name_display,
            meta.message_count,
            age,
        );
    }

    eprint!("Select [1-{}] or Enter for most recent: ", display_count);
    let _ = std::io::stderr().flush();

    let mut input = String::new();
    if std::io::stdin().read_line(&mut input).is_err() {
        return Some(sessions[0].session_id.clone());
    }

    let input = input.trim();
    if input.is_empty() {
        return Some(sessions[0].session_id.clone());
    }

    match input.parse::<usize>() {
        Ok(n) if n >= 1 && n <= display_count => {
            Some(sessions[n - 1].session_id.clone())
        }
        _ => {
            eprintln!("Invalid selection, using most recent session.");
            Some(sessions[0].session_id.clone())
        }
    }
}

/// Truncate a string to at most `max_len` characters, appending "..." if truncated.
fn truncate_str(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        format!("{}...", &s[..max_len.saturating_sub(3)])
    }
}

/// Format a duration between `now` and `then` as a human-readable relative time.
fn format_relative_time(
    now: chrono::DateTime<chrono::Utc>,
    then: chrono::DateTime<chrono::Utc>,
) -> String {
    let secs = now.signed_duration_since(then).num_seconds();
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86400)
    }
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
