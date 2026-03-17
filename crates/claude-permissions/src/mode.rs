//! Permission modes that control how Claude Code handles tool approvals.
//!
//! Each mode defines a different level of user interaction required before
//! executing tools. The mode can be set via CLI flags, environment variables,
//! or the settings system.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// The permission mode governing how tool invocations are approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Default interactive mode. The user is prompted for each tool invocation
    /// that is not covered by an explicit allow/deny rule.
    Default,

    /// Plan mode. Claude can only read and search; all write/execute operations
    /// require explicit user approval regardless of rules.
    Plan,

    /// Auto mode. Tools classified as safe by the two-stage classifier are
    /// executed without prompting. Potentially dangerous tools still require
    /// approval.
    Auto,

    /// Accept-edits mode. File edits are auto-approved, but other potentially
    /// dangerous operations (shell commands, network access) still prompt.
    AcceptEdits,

    /// Don't-ask mode. All tools are auto-approved without prompting. This is
    /// intended for non-interactive / CI environments.
    DontAsk,

    /// Bypass permissions entirely. Only available when the
    /// `CLAUDE_BYPASS_PERMISSIONS` environment variable is set. Skips all
    /// permission checks including deny rules.
    BypassPermissions,
}

impl PermissionMode {
    /// Returns a human-readable description of the mode's behavior.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Default => {
                "Interactive mode: prompts for each unrecognized tool invocation"
            }
            Self::Plan => {
                "Plan mode: read/search allowed, all writes require approval"
            }
            Self::Auto => {
                "Auto mode: safe tools run automatically, risky tools prompt"
            }
            Self::AcceptEdits => {
                "Accept-edits mode: file edits auto-approved, other ops prompt"
            }
            Self::DontAsk => {
                "Don't-ask mode: all tools auto-approved without prompting"
            }
            Self::BypassPermissions => {
                "Bypass mode: all permission checks skipped (requires env var)"
            }
        }
    }

    /// Returns `true` if this mode auto-approves file edits without prompting.
    pub fn auto_approves_edits(&self) -> bool {
        matches!(
            self,
            Self::AcceptEdits | Self::DontAsk | Self::BypassPermissions
        )
    }

    /// Returns `true` if this mode restricts execution to read-only operations.
    pub fn is_read_only(&self) -> bool {
        matches!(self, Self::Plan)
    }

    /// Returns `true` if this mode uses the safety classifier for auto-approval.
    pub fn uses_classifier(&self) -> bool {
        matches!(self, Self::Auto)
    }

    /// Returns `true` if this mode skips all permission checks.
    pub fn is_bypass(&self) -> bool {
        matches!(self, Self::BypassPermissions)
    }

    /// Returns `true` if this mode auto-approves all tools.
    pub fn auto_approves_all(&self) -> bool {
        matches!(self, Self::DontAsk | Self::BypassPermissions)
    }

    /// Resolve the default permission mode from settings JSON.
    ///
    /// Looks for `"permissions.mode"` in the provided settings value and parses
    /// it. Returns [`PermissionMode::Default`] if the key is absent or invalid.
    pub fn from_settings(settings: &serde_json::Value) -> Self {
        settings
            .get("permissions")
            .and_then(|p| p.get("mode"))
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse().ok())
            .unwrap_or(Self::Default)
    }
}

impl Default for PermissionMode {
    fn default() -> Self {
        Self::Default
    }
}

impl fmt::Display for PermissionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Default => "default",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::AcceptEdits => "accept-edits",
            Self::DontAsk => "dont-ask",
            Self::BypassPermissions => "bypass-permissions",
        };
        f.write_str(label)
    }
}

impl FromStr for PermissionMode {
    type Err = PermissionModeParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().replace('_', "-").as_str() {
            "default" => Ok(Self::Default),
            "plan" => Ok(Self::Plan),
            "auto" => Ok(Self::Auto),
            "accept-edits" | "acceptedits" => Ok(Self::AcceptEdits),
            "dont-ask" | "dontask" | "don't-ask" => Ok(Self::DontAsk),
            "bypass-permissions" | "bypasspermissions" | "bypass" => {
                Ok(Self::BypassPermissions)
            }
            _ => Err(PermissionModeParseError(s.to_owned())),
        }
    }
}

/// Error returned when a string cannot be parsed into a [`PermissionMode`].
#[derive(Debug, Clone, thiserror::Error)]
#[error("unknown permission mode: {0:?}")]
pub struct PermissionModeParseError(pub String);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_display_parse() {
        let modes = [
            PermissionMode::Default,
            PermissionMode::Plan,
            PermissionMode::Auto,
            PermissionMode::AcceptEdits,
            PermissionMode::DontAsk,
            PermissionMode::BypassPermissions,
        ];
        for mode in modes {
            let s = mode.to_string();
            let parsed: PermissionMode = s.parse().unwrap();
            assert_eq!(mode, parsed);
        }
    }

    #[test]
    fn parse_case_insensitive() {
        assert_eq!("AUTO".parse::<PermissionMode>().unwrap(), PermissionMode::Auto);
        assert_eq!("Plan".parse::<PermissionMode>().unwrap(), PermissionMode::Plan);
        assert_eq!("DONT_ASK".parse::<PermissionMode>().unwrap(), PermissionMode::DontAsk);
    }

    #[test]
    fn from_settings_valid() {
        let val = serde_json::json!({ "permissions": { "mode": "auto" } });
        assert_eq!(PermissionMode::from_settings(&val), PermissionMode::Auto);
    }

    #[test]
    fn from_settings_missing() {
        let val = serde_json::json!({});
        assert_eq!(PermissionMode::from_settings(&val), PermissionMode::Default);
    }
}
