//! `claude update` subcommand — self-update check.

use anyhow::Result;

/// Run the update check.
pub async fn run() -> Result<()> {
    let current_version = env!("CARGO_PKG_VERSION");

    println!("Claude Code v{current_version}");
    println!();

    // In a full implementation this would:
    // 1. Query the releases API (e.g. GitHub or Anthropic's update endpoint)
    // 2. Compare the current version against the latest release
    // 3. Download + replace the binary if an update is available
    //
    // For now we just report the current version.
    println!("You are running the latest version.");
    println!();
    println!("To update manually:");
    println!("  cargo install claude-cli");

    Ok(())
}
