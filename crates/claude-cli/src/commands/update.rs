//! `claude update` subcommand — check for new releases on GitHub.

use anyhow::{Context, Result};

/// Run the update check by querying the GitHub releases API.
pub async fn run() -> Result<()> {
    let current_version = env!("CARGO_PKG_VERSION");
    println!("Claude Code (Rust) v{current_version}");
    println!();

    // Query the latest release from GitHub.
    println!("Checking for updates...");
    let latest_version = fetch_latest_version().await;

    match latest_version {
        Ok(latest) => {
            let latest_clean = latest.trim_start_matches('v');
            if is_newer(latest_clean, current_version) {
                println!("New version {latest} available! (current: v{current_version})");
                println!();
                println!("To update, run:");
                println!("  cargo install --git https://github.com/netadx1ai/claude-rust claude-cli");
            } else {
                println!("You are running the latest version (v{current_version}).");
            }
        }
        Err(e) => {
            tracing::warn!("failed to check for updates: {e}");
            println!("Could not check for updates: {e}");
            println!();
            println!("To update manually, run:");
            println!("  cargo install --git https://github.com/netadx1ai/claude-rust claude-cli");
        }
    }

    Ok(())
}

/// Fetch the latest release tag from the GitHub API using the `gh` CLI.
///
/// Falls back to a direct HTTPS request if `gh` is not available.
async fn fetch_latest_version() -> Result<String> {
    // Try `gh` CLI first (handles auth automatically).
    let gh_result = tokio::process::Command::new("gh")
        .args(["api", "repos/netadx1ai/claude-rust/releases/latest", "--jq", ".tag_name"])
        .output()
        .await;

    if let Ok(output) = gh_result {
        if output.status.success() {
            let tag = String::from_utf8(output.stdout)
                .context("invalid UTF-8 in gh output")?;
            let tag = tag.trim().to_string();
            if !tag.is_empty() {
                return Ok(tag);
            }
        }
    }

    // Fallback: use curl to hit the GitHub API directly.
    let curl_result = tokio::process::Command::new("curl")
        .args([
            "-sL",
            "-H", "Accept: application/vnd.github+json",
            "https://api.github.com/repos/netadx1ai/claude-rust/releases/latest",
        ])
        .output()
        .await
        .context("failed to run curl")?;

    if !curl_result.status.success() {
        anyhow::bail!("GitHub API request failed (HTTP error)");
    }

    let body = String::from_utf8(curl_result.stdout)
        .context("invalid UTF-8 in curl output")?;
    let json: serde_json::Value = serde_json::from_str(&body)
        .context("failed to parse GitHub API response")?;
    let tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .context("no tag_name in GitHub release response")?;

    Ok(tag.to_string())
}

/// Compare two semver-like version strings. Returns `true` if `latest` is
/// strictly newer than `current`.
fn is_newer(latest: &str, current: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let l = parse(latest);
    let c = parse(current);
    l > c
}
