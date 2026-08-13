//! `clauderust a2a` subcommand — start an A2A (Agent-to-Agent) protocol server.
//!
//! Loads configuration from `~/.claude/a2a.toml` (or an explicit `--config`
//! path), applies environment-variable overrides, then applies any CLI flag
//! overrides (highest priority). The server runs until SIGINT / SIGTERM.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use claude_core::a2a::{A2aConfig, A2aServer};

/// Start the A2A HTTP server.
///
/// # Argument priority (highest → lowest)
/// 1. CLI flags (`--port`, `--host`)
/// 2. Environment variables (`CC_A2A_PORT`, `CC_A2A_HOST`, …)
/// 3. Config file (`a2a.toml`)
/// 4. Compiled-in defaults (`127.0.0.1:8080`)
pub async fn run(
    port: Option<u16>,
    host: Option<String>,
    config_path: Option<PathBuf>,
) -> Result<()> {
    // Load config from file + env vars.
    let mut config = A2aConfig::load(config_path);

    // CLI flag overrides (highest priority).
    if let Some(p) = port {
        config.port = p;
    }
    if let Some(h) = host {
        config.host = h;
    }

    let server = Arc::new(A2aServer::new(config).await?);
    let bound_addr = server.start().await?;

    eprintln!("A2A agent listening on http://{}", bound_addr);

    // Wait for SIGINT or SIGTERM.
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigint = signal(SignalKind::interrupt())?;
        let mut sigterm = signal(SignalKind::terminate())?;
        tokio::select! {
            _ = sigint.recv() => {},
            _ = sigterm.recv() => {},
        }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await?;
    }

    eprintln!("Shutting down A2A server...");
    Ok(())
}
