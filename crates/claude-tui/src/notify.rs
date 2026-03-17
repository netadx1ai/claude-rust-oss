//! Notification support — terminal bell and OS notifications.
//!
//! Provides a simple cross-platform notification mechanism:
//! - Terminal BEL character (works everywhere)
//! - macOS: `osascript` for a native notification banner

/// Send a system notification if notifications are enabled.
///
/// Uses the terminal bell as a simple cross-platform notification, avoiding
/// heavy notification crate dependencies.  On macOS, also attempts a native
/// notification via `osascript`.
pub fn notify_completion(title: &str, body: &str, enabled: bool) {
    if !enabled {
        return;
    }
    // BEL character — terminal bell, supported in every terminal emulator.
    eprint!("\x07");

    // On macOS, also try osascript for a proper notification banner.
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            body.replace('"', "\\\""),
            title.replace('"', "\\\"")
        );
        let _ = std::process::Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .output();
    }

    // Suppress unused-variable warnings on non-macOS platforms.
    #[cfg(not(target_os = "macos"))]
    {
        let _ = title;
        let _ = body;
    }
}
