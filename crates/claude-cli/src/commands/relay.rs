//! `clauderust relay` — standalone relay server command.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;

use claude_core::{RelayConfig, RelayServer};

/// Run the standalone relay server.
pub async fn run(config_path: Option<PathBuf>) -> Result<()> {
    let config = if let Some(path) = config_path {
        RelayConfig::load_from_file(&path)?
    } else {
        RelayConfig::load()?
    };

    if config.auth_token.is_none() {
        eprintln!("WARN: relay is running without authentication (set CC_RELAY_AUTH_TOKEN)");
    }

    let server = Arc::new(RelayServer::new(config));
    let addr = server.start().await?;
    eprintln!("Relay listening on http://{}", addr);

    // Wait for Ctrl+C.
    tokio::signal::ctrl_c().await?;
    eprintln!("\nShutting down relay...");
    server.shutdown().await;

    Ok(())
}
