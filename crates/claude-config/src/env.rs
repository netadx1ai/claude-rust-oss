//! Environment variable handling for Claude Code.
//!
//! Provides typed accessors for all `CLAUDE_CODE_*`, `ANTHROPIC_*`, and
//! `DISABLE_*` environment variables, plus feature flag overrides.

use std::path::PathBuf;

/// Centralized access to all Claude Code environment variables.
///
/// All methods read from the current process environment. No caching is
/// performed — each call reads the env var fresh so that changes during
/// execution are picked up.
#[derive(Debug, Clone, Copy, Default)]
pub struct EnvVars;

impl EnvVars {
    // ── CC_* / ANTHROPIC_* / CLAUDE_* aliases ──────────────
    //
    // Priority: CC_* (clauderust-native) → ANTHROPIC_* (SDK standard) → CLAUDE_*
    // This matches JS Claude Code behaviour so users with existing env setups
    // don't need to change anything.

    /// API key.
    /// Checks: `CC_API_KEY` → `ANTHROPIC_API_KEY` → `CLAUDE_API_KEY`
    pub fn api_key() -> Option<String> {
        Self::get_non_empty("CC_API_KEY")
            .or_else(|| Self::get_non_empty("ANTHROPIC_API_KEY"))
            .or_else(|| Self::get_non_empty("CLAUDE_API_KEY"))
    }

    /// Custom API base URL.
    /// Checks: `CC_BASE_URL` → `ANTHROPIC_BASE_URL` → `CLAUDE_BASE_URL`
    pub fn api_base_url() -> Option<String> {
        Self::get_non_empty("CC_BASE_URL")
            .or_else(|| Self::get_non_empty("ANTHROPIC_BASE_URL"))
            .or_else(|| Self::get_non_empty("CLAUDE_BASE_URL"))
    }

    /// Model override.
    /// Checks: `CC_MODEL` → `ANTHROPIC_MODEL` → `CLAUDE_MODEL`
    pub fn model_override() -> Option<String> {
        Self::get_non_empty("CC_MODEL")
            .or_else(|| Self::get_non_empty("ANTHROPIC_MODEL"))
            .or_else(|| Self::get_non_empty("CLAUDE_MODEL"))
    }

    /// Small / fast model override (`CC_SMALL_MODEL`).
    pub fn small_model_override() -> Option<String> {
        Self::get_non_empty("CC_SMALL_MODEL")
    }

    /// Session access token (`CC_SESSION_TOKEN` or `CLAUDE_CODE_SESSION_ACCESS_TOKEN`).
    /// Checks: `CC_SESSION_TOKEN` → `CLAUDE_CODE_SESSION_ACCESS_TOKEN`
    pub fn session_access_token() -> Option<String> {
        Self::get_non_empty("CC_SESSION_TOKEN")
            .or_else(|| Self::get_non_empty("CLAUDE_CODE_SESSION_ACCESS_TOKEN"))
    }

    /// Custom config directory (`CC_CONFIG_DIR`).
    pub fn config_dir() -> Option<PathBuf> {
        Self::get_non_empty("CC_CONFIG_DIR").map(PathBuf::from)
    }

    /// Maximum turns (`CC_MAX_TURNS`).
    pub fn max_turns() -> Option<u32> {
        Self::get_parsed("CC_MAX_TURNS")
    }

    /// Enable debug mode (`CC_DEBUG`).
    pub fn debug() -> bool {
        Self::is_truthy("CC_DEBUG")
    }

    /// Enable verbose output (`CC_VERBOSE`).
    pub fn verbose() -> bool {
        Self::is_truthy("CC_VERBOSE")
    }

    /// Disable auto-update checks (`CC_DISABLE_AUTO_UPDATE`).
    pub fn disable_auto_update() -> bool {
        Self::is_truthy("CC_DISABLE_AUTO_UPDATE")
    }

    /// Custom output format (`CC_OUTPUT_FORMAT`): json, text, stream.
    pub fn output_format() -> Option<String> {
        Self::get_non_empty("CC_OUTPUT_FORMAT")
    }

    /// Git mode — non-interactive (`CC_GIT_MODE`).
    pub fn git_mode() -> bool {
        Self::is_truthy("CC_GIT_MODE")
    }

    /// Headless / non-interactive mode (`CC_HEADLESS`).
    pub fn headless() -> bool {
        Self::is_truthy("CC_HEADLESS")
    }

    /// Custom system prompt (`CC_SYSTEM_PROMPT`).
    pub fn system_prompt() -> Option<String> {
        Self::get_non_empty("CC_SYSTEM_PROMPT")
    }

    /// Thinking budget (`CC_THINKING_BUDGET`).
    pub fn thinking_budget() -> Option<u32> {
        Self::get_parsed("CC_THINKING_BUDGET")
    }

    // ── DISABLE_* ───────────────────────────────────────────

    /// Disable telemetry (`CC_DISABLE_TELEMETRY` or `DO_NOT_TRACK`).
    pub fn disable_telemetry() -> bool {
        Self::is_truthy("CC_DISABLE_TELEMETRY") || Self::is_truthy("DO_NOT_TRACK")
    }

    /// Disable error reporting (`CC_DISABLE_ERROR_REPORTING`).
    pub fn disable_error_reporting() -> bool {
        Self::is_truthy("CC_DISABLE_ERROR_REPORTING")
    }

    /// Disable auto-compact (`CC_DISABLE_AUTO_COMPACT`).
    pub fn disable_auto_compact() -> bool {
        Self::is_truthy("CC_DISABLE_AUTO_COMPACT")
    }

    /// Disable file checkpointing (`CC_DISABLE_CHECKPOINTS`).
    pub fn disable_checkpoints() -> bool {
        Self::is_truthy("CC_DISABLE_CHECKPOINTS")
    }

    /// Disable notifications (`CC_DISABLE_NOTIFICATIONS`).
    pub fn disable_notifications() -> bool {
        Self::is_truthy("CC_DISABLE_NOTIFICATIONS")
    }

    // ── v2.1.81 additions ────────────────────────────────────

    /// Custom model injection (enterprise).
    pub fn custom_model_option() -> Option<String> {
        Self::get_non_empty("ANTHROPIC_CUSTOM_MODEL_OPTION")
    }

    /// Custom model display name (enterprise).
    pub fn custom_model_option_name() -> Option<String> {
        Self::get_non_empty("ANTHROPIC_CUSTOM_MODEL_OPTION_NAME")
    }

    /// Custom model description (enterprise).
    pub fn custom_model_option_description() -> Option<String> {
        Self::get_non_empty("ANTHROPIC_CUSTOM_MODEL_OPTION_DESCRIPTION")
    }

    /// CCR bundle upload enabled.
    pub fn ccr_enable_bundle() -> bool {
        Self::is_truthy("CCR_ENABLE_BUNDLE")
    }

    /// CCR force bundle upload.
    pub fn ccr_force_bundle() -> bool {
        Self::is_truthy("CCR_FORCE_BUNDLE")
    }

    /// Account tagged ID for telemetry.
    pub fn account_tagged_id() -> Option<String> {
        Self::get_non_empty("CLAUDE_CODE_ACCOUNT_TAGGED_ID")
    }

    /// Extra metadata JSON for API requests.
    pub fn extra_metadata() -> Option<String> {
        Self::get_non_empty("CLAUDE_CODE_EXTRA_METADATA")
    }

    /// New init flow enabled.
    pub fn new_init() -> bool {
        Self::is_truthy("CLAUDE_CODE_NEW_INIT")
    }

    /// Skip network errors in fast mode.
    pub fn skip_fast_mode_network_errors() -> bool {
        Self::is_truthy("CLAUDE_CODE_SKIP_FAST_MODE_NETWORK_ERRORS")
    }

    /// Use PowerShell tool instead of Bash (Windows).
    pub fn use_powershell_tool() -> bool {
        Self::is_truthy("CLAUDE_CODE_USE_POWERSHELL_TOOL")
    }

    /// Scrub sensitive env vars from subprocess environments.
    pub fn subprocess_env_scrub() -> bool {
        Self::is_truthy("CLAUDE_CODE_SUBPROCESS_ENV_SCRUB")
    }

    /// Workspace host path mappings (container/remote).
    pub fn workspace_host_paths() -> Option<String> {
        Self::get_non_empty("CLAUDE_CODE_WORKSPACE_HOST_PATHS")
    }

    /// Extra guidelines for cowork memory.
    pub fn cowork_memory_extra_guidelines() -> Option<String> {
        Self::get_non_empty("CLAUDE_COWORK_MEMORY_EXTRA_GUIDELINES")
    }

    /// Simple/bare mode (`CLAUDE_CODE_SIMPLE=1`, set by `--bare`).
    pub fn simple_mode() -> bool {
        Self::is_truthy("CLAUDE_CODE_SIMPLE")
    }

    /// MCP OAuth client metadata URL override.
    pub fn mcp_oauth_client_metadata_url() -> Option<String> {
        Self::get_non_empty("MCP_OAUTH_CLIENT_METADATA_URL")
    }

    /// Review remote name override.
    pub fn review_remote() -> Option<String> {
        Self::get_non_empty("REVIEW_REMOTE")
    }

    // ── Feature flags ───────────────────────────────────────

    /// Force-enable or force-disable a feature via `CC_FEATURE_<NAME>=1|0`.
    pub fn feature_flag(name: &str) -> Option<bool> {
        let var_name = format!("CC_FEATURE_{}", name.to_uppercase().replace('-', "_"));
        Self::get_non_empty(&var_name).map(|v| Self::parse_truthy(&v))
    }

    // ── Helpers ─────────────────────────────────────────────

    /// Returns the value of an env var if it exists and is non-empty.
    fn get_non_empty(name: &str) -> Option<String> {
        std::env::var(name).ok().filter(|v| !v.is_empty())
    }

    /// Returns true if the env var is set to a truthy value (`1`, `true`, `yes`).
    fn is_truthy(name: &str) -> bool {
        Self::get_non_empty(name).is_some_and(|v| Self::parse_truthy(&v))
    }

    /// Parses a string as truthy.
    fn parse_truthy(val: &str) -> bool {
        matches!(val.to_lowercase().as_str(), "1" | "true" | "yes")
    }

    /// Parses an env var as the given type.
    fn get_parsed<T: std::str::FromStr>(name: &str) -> Option<T> {
        Self::get_non_empty(name).and_then(|v| v.parse().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_key_alias_priority() {
        unsafe {
            // CC_API_KEY wins over ANTHROPIC_API_KEY
            std::env::set_var("CC_API_KEY", "cc-key");
            std::env::set_var("ANTHROPIC_API_KEY", "anthropic-key");
            assert_eq!(EnvVars::api_key().as_deref(), Some("cc-key"));
            std::env::remove_var("CC_API_KEY");
            // ANTHROPIC_API_KEY wins over CLAUDE_API_KEY
            std::env::set_var("CLAUDE_API_KEY", "claude-key");
            assert_eq!(EnvVars::api_key().as_deref(), Some("anthropic-key"));
            std::env::remove_var("ANTHROPIC_API_KEY");
            // CLAUDE_API_KEY fallback
            assert_eq!(EnvVars::api_key().as_deref(), Some("claude-key"));
            std::env::remove_var("CLAUDE_API_KEY");
        }
    }

    #[test]
    fn base_url_alias_priority() {
        unsafe {
            std::env::set_var("ANTHROPIC_BASE_URL", "https://api.anthropic.com");
            assert_eq!(EnvVars::api_base_url().as_deref(), Some("https://api.anthropic.com"));
            std::env::remove_var("ANTHROPIC_BASE_URL");
        }
    }

    #[test]
    fn model_alias_priority() {
        unsafe {
            std::env::set_var("ANTHROPIC_MODEL", "claude-opus-4-6");
            assert_eq!(EnvVars::model_override().as_deref(), Some("claude-opus-4-6"));
            std::env::remove_var("ANTHROPIC_MODEL");
        }
    }

    #[test]
    fn parse_truthy_values() {
        assert!(EnvVars::parse_truthy("1"));
        assert!(EnvVars::parse_truthy("true"));
        assert!(EnvVars::parse_truthy("True"));
        assert!(EnvVars::parse_truthy("yes"));
        assert!(!EnvVars::parse_truthy("0"));
        assert!(!EnvVars::parse_truthy("false"));
        assert!(!EnvVars::parse_truthy("no"));
        assert!(!EnvVars::parse_truthy(""));
    }
}
