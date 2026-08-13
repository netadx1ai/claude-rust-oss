//! `clauderust acp` subcommand — start an ACP (Agent Client Protocol) server.
//!
//! Loads configuration from `~/.claude/acp.toml` (or an explicit `--config`
//! path), applies environment-variable overrides, then applies any CLI flag
//! overrides (highest priority). The server runs until SIGINT / SIGTERM.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use claude_core::acp::{AcpConfig, AcpServer};

/// Start the ACP HTTP server.
///
/// # Argument priority (highest -> lowest)
/// 1. CLI flags (`--port`, `--host`)
/// 2. Environment variables (`CC_ACP_PORT`, `CC_ACP_HOST`, ...)
/// 3. Config file (`acp.toml`)
/// 4. Compiled-in defaults (`0.0.0.0:8082`)
pub async fn run(
    port: Option<u16>,
    host: Option<String>,
    config_path: Option<PathBuf>,
) -> Result<()> {
    // Load config from file + env vars.
    let mut config = AcpConfig::load(config_path);

    // CLI flag overrides (highest priority).
    if let Some(p) = port {
        config.port = p;
    }
    if let Some(h) = host {
        config.host = h;
    }

    let server = Arc::new(AcpServer::new(config).await?);
    let bound_addr = server.start().await?;

    eprintln!("ACP agent listening on http://{}", bound_addr);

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

    eprintln!("Shutting down ACP server...");
    Ok(())
}
