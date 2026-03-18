//! `clauderust login` and `clauderust logout` commands.

use anyhow::Result;
use claude_config::auth::{oauth_browser_flow, OAuthConfig};

/// Run the OAuth login flow to obtain and store an API key.
pub async fn run() -> Result<()> {
    eprintln!("Authenticating with Anthropic…");
    eprintln!("This will open your browser to authorize clauderust.");
    eprintln!();

    // Use claude.ai OAuth with all scopes including org:create_api_key.
    // If the account supports it, an API key will be created.
    let config = OAuthConfig::default();
    let cred = oauth_browser_flow(&config).await?;

    match cred.method {
        claude_config::auth::AuthMethod::ApiKey => {
            eprintln!("Login successful! API key created and stored in macOS Keychain.");
        }
        _ => {
            eprintln!("Login successful! OAuth token stored in macOS Keychain.");
        }
    }
    eprintln!("You can now use `clauderust` directly.");

    Ok(())
}

/// Remove stored credentials.
pub async fn logout() -> Result<()> {
    let mut removed = false;

    if cfg!(target_os = "macos") {
        // Remove managed API key.
        let status = std::process::Command::new("security")
            .args(["delete-generic-password", "-s", "Claude Code"])
            .output();
        if let Ok(out) = status {
            if out.status.success() {
                removed = true;
            }
        }

        // Remove clauderust's own OAuth entry.
        let status = std::process::Command::new("security")
            .args(["delete-generic-password", "-s", "claude-code"])
            .output();
        if let Ok(out) = status {
            if out.status.success() {
                removed = true;
            }
        }
    }

    if removed {
        eprintln!("Logged out. Credentials removed from keychain.");
    } else {
        eprintln!("No stored credentials found.");
    }

    Ok(())
}
