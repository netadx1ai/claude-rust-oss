//! Hook system for Claude Code lifecycle events.

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

/// The type of hook event.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum HookType {
    /// Before a tool is invoked.
    PreToolUse,
    /// After a tool has been invoked.
    PostToolUse,
    /// When the agent stops.
    Stop,
    /// When a sub-agent stops.
    SubagentStop,
    /// On session initialization.
    Init,
    /// Periodic maintenance.
    Maintenance,
    /// Before context compaction.
    PreCompact,
    /// When the user submits a prompt.
    UserPromptSubmit,
}

impl std::fmt::Display for HookType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PreToolUse => write!(f, "pre_tool_use"),
            Self::PostToolUse => write!(f, "post_tool_use"),
            Self::Stop => write!(f, "stop"),
            Self::SubagentStop => write!(f, "subagent_stop"),
            Self::Init => write!(f, "init"),
            Self::Maintenance => write!(f, "maintenance"),
            Self::PreCompact => write!(f, "pre_compact"),
            Self::UserPromptSubmit => write!(f, "user_prompt_submit"),
        }
    }
}

/// Configuration for a single hook.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookConfig {
    /// The event type that triggers this hook.
    pub event: HookType,
    /// The shell command to execute.
    pub command: String,
    /// Timeout in milliseconds (default: 10_000).
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    /// Optional tool name filter (for PreToolUse / PostToolUse).
    #[serde(default)]
    pub tool_name: Option<String>,
}

fn default_timeout_ms() -> u64 {
    10_000
}

/// Result from executing a hook.
#[derive(Debug, Clone)]
pub struct HookResult {
    /// The hook that was executed.
    pub hook_type: HookType,
    /// Whether execution succeeded.
    pub success: bool,
    /// Stdout from the command.
    pub stdout: String,
    /// Stderr from the command.
    pub stderr: String,
    /// If the hook requested blocking.
    pub blocking_error: Option<String>,
    /// Exit code.
    pub exit_code: Option<i32>,
}

impl HookResult {
    /// Whether this hook result blocks the operation.
    pub fn is_blocking(&self) -> bool {
        self.blocking_error.is_some()
    }
}

/// Executes hooks as shell commands.
#[derive(Debug, Clone)]
pub struct HookRunner {
    /// Registered hooks indexed by event type.
    hooks: HashMap<HookType, Vec<HookConfig>>,
}

impl HookRunner {
    /// Create a new HookRunner with the given hook configurations.
    pub fn new(configs: Vec<HookConfig>) -> Self {
        let mut hooks: HashMap<HookType, Vec<HookConfig>> = HashMap::new();
        for config in configs {
            hooks.entry(config.event.clone()).or_default().push(config);
        }
        Self { hooks }
    }

    /// Create an empty HookRunner with no hooks.
    pub fn empty() -> Self {
        Self {
            hooks: HashMap::new(),
        }
    }

    /// Run all hooks for the given event type.
    pub fn run_hooks(
        &self,
        event: &HookType,
        env_vars: &HashMap<String, String>,
    ) -> Vec<HookResult> {
        let Some(hooks) = self.hooks.get(event) else {
            return vec![];
        };

        hooks
            .iter()
            .map(|hook| self.run_single_hook(hook, env_vars))
            .collect()
    }

    /// Run hooks for a tool-specific event, filtering by tool name.
    pub fn run_tool_hooks(
        &self,
        event: &HookType,
        tool_name: &str,
        env_vars: &HashMap<String, String>,
    ) -> Vec<HookResult> {
        let Some(hooks) = self.hooks.get(event) else {
            return vec![];
        };

        hooks
            .iter()
            .filter(|h| {
                h.tool_name
                    .as_ref()
                    .is_none_or(|name| name == tool_name)
            })
            .map(|hook| self.run_single_hook(hook, env_vars))
            .collect()
    }

    /// Execute a single hook command.
    fn run_single_hook(
        &self,
        hook: &HookConfig,
        env_vars: &HashMap<String, String>,
    ) -> HookResult {
        debug!("Running {} hook: {}", hook.event, hook.command);

        let timeout = Duration::from_millis(hook.timeout_ms);

        let mut cmd = std::process::Command::new("sh");
        cmd.arg("-c").arg(&hook.command);

        // Set environment variables
        for (key, value) in env_vars {
            cmd.env(key, value);
        }

        let result = match cmd.output() {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout).to_string();
                let stderr = String::from_utf8_lossy(&output.stderr).to_string();

                // Check if the hook returned a blocking error
                let blocking_error = parse_blocking_error(&stdout);

                HookResult {
                    hook_type: hook.event.clone(),
                    success: output.status.success(),
                    stdout,
                    stderr,
                    blocking_error,
                    exit_code: output.status.code(),
                }
            }
            Err(e) => {
                warn!("Hook execution failed: {}", e);
                HookResult {
                    hook_type: hook.event.clone(),
                    success: false,
                    stdout: String::new(),
                    stderr: e.to_string(),
                    blocking_error: None,
                    exit_code: None,
                }
            }
        };

        let _ = timeout; // Timeout would be used with async execution

        result
    }

    /// Check if any hooks are registered for the given event.
    pub fn has_hooks_for(&self, event: &HookType) -> bool {
        self.hooks
            .get(event)
            .is_some_and(|hooks| !hooks.is_empty())
    }
}

/// Parse a blocking error from hook stdout.
///
/// If the output contains a JSON object with a `blockingError` field,
/// that value is extracted as the blocking message.
fn parse_blocking_error(stdout: &str) -> Option<String> {
    let trimmed = stdout.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(err) = value.get("blockingError") {
            return err.as_str().map(|s| s.to_string());
        }
    }
    None
}
