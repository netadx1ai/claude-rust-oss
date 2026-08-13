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
    /// After a tool invocation that returned an error.
    PostToolUseFailure,
    /// When the agent stops.
    Stop,
    /// When a sub-agent starts.
    SubagentStart,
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
    /// A notification event.
    Notification,
    /// When a session starts.
    SessionStart,
    /// When a session ends.
    SessionEnd,
    /// When a permission request is made.
    PermissionRequest,
    /// Session setup phase.
    Setup,
    /// When a teammate is idle.
    TeammateIdle,
    /// When a task is completed.
    TaskCompleted,
    /// When configuration changes.
    ConfigChange,
    /// When a worktree is created.
    WorktreeCreate,
    /// When a worktree is removed.
    WorktreeRemove,
    /// When instructions are loaded.
    InstructionsLoaded,
    /// When an MCP elicitation prompt is received.
    Elicitation,
    /// When an MCP elicitation response is sent.
    ElicitationResult,
}

impl std::fmt::Display for HookType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PreToolUse => write!(f, "pre_tool_use"),
            Self::PostToolUse => write!(f, "post_tool_use"),
            Self::PostToolUseFailure => write!(f, "post_tool_use_failure"),
            Self::Stop => write!(f, "stop"),
            Self::SubagentStart => write!(f, "subagent_start"),
            Self::SubagentStop => write!(f, "subagent_stop"),
            Self::Init => write!(f, "init"),
            Self::Maintenance => write!(f, "maintenance"),
            Self::PreCompact => write!(f, "pre_compact"),
            Self::UserPromptSubmit => write!(f, "user_prompt_submit"),
            Self::Notification => write!(f, "notification"),
            Self::SessionStart => write!(f, "session_start"),
            Self::SessionEnd => write!(f, "session_end"),
            Self::PermissionRequest => write!(f, "permission_request"),
            Self::Setup => write!(f, "setup"),
            Self::TeammateIdle => write!(f, "teammate_idle"),
            Self::TaskCompleted => write!(f, "task_completed"),
            Self::ConfigChange => write!(f, "config_change"),
            Self::WorktreeCreate => write!(f, "worktree_create"),
            Self::WorktreeRemove => write!(f, "worktree_remove"),
            Self::InstructionsLoaded => write!(f, "instructions_loaded"),
            Self::Elicitation => write!(f, "elicitation"),
            Self::ElicitationResult => write!(f, "elicitation_result"),
        }
    }
}

/// The implementation type of a hook.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum HookImplType {
    /// Shell command execution (default).
    #[default]
    Command,
    /// LLM prompt evaluation.
    Prompt,
    /// HTTP POST to URL.
    Http,
    /// Sub-agent verifier.
    Agent,
}

/// Configuration for a single hook.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookConfig {
    /// The event type that triggers this hook.
    pub event: HookType,
    /// The shell command to execute (for Command type).
    pub command: String,
    /// Timeout in milliseconds (default: 10_000).
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    /// Optional tool name filter (pipe-separated for multiple, e.g. "Bash|Write|Edit").
    #[serde(default)]
    pub tool_name: Option<String>,
    /// Hook implementation type (command, prompt, http, agent).
    #[serde(default, rename = "type")]
    pub hook_impl_type: HookImplType,
    /// If true, auto-remove after first execution.
    #[serde(default)]
    pub once: bool,
    /// If true, exit code 2 re-wakes the model after this hook runs.
    #[serde(default, rename = "asyncRewake")]
    pub async_rewake: bool,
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

    /// Parse hook configs from the settings JSON `hooks` field.
    ///
    /// Expected format (matching the JS Claude Code settings schema):
    /// ```json
    /// {
    ///   "pre_tool_use": [{ "command": "...", "tool_name": "Bash", "timeout_ms": 5000 }],
    ///   "post_tool_use": [{ "command": "..." }],
    ///   "init": [{ "command": "..." }]
    /// }
    /// ```
    ///
    /// Each key is a hook event name (snake_case). The value is an array of
    /// objects with at least a `command` field. Returns an empty vec if parsing
    /// fails or the value is not an object.
    pub fn parse_settings_configs(value: &serde_json::Value) -> Vec<HookConfig> {
        let Some(obj) = value.as_object() else {
            warn!("hooks settings value is not an object, ignoring");
            return Vec::new();
        };

        let mut configs: Vec<HookConfig> = Vec::new();

        for (event_key, entries) in obj {
            let event: HookType = match serde_json::from_value(
                serde_json::Value::String(event_key.clone()),
            ) {
                Ok(e) => e,
                Err(_) => {
                    warn!("Unknown hook event type: {event_key}, skipping");
                    continue;
                }
            };

            let Some(entries_arr) = entries.as_array() else {
                warn!("hooks.{event_key} is not an array, skipping");
                continue;
            };

            for entry in entries_arr {
                let Some(command) = entry.get("command").and_then(|c| c.as_str()) else {
                    warn!("hook entry under {event_key} missing 'command', skipping");
                    continue;
                };

                let timeout_ms = entry
                    .get("timeout_ms")
                    .and_then(|v| v.as_u64())
                    .unwrap_or_else(default_timeout_ms);

                let tool_name = entry
                    .get("tool_name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                configs.push(HookConfig {
                    event: event.clone(),
                    command: command.to_string(),
                    timeout_ms,
                    tool_name,
                    hook_impl_type: HookImplType::default(),
                    once: false,
                    async_rewake: false,
                });
            }
        }

        debug!("Parsed {} hook config(s) from settings", configs.len());
        configs
    }

    /// Create a HookRunner from the settings JSON `hooks` field.
    ///
    /// Convenience wrapper around `parse_settings_configs` + `HookRunner::new`.
    pub fn from_settings(value: &serde_json::Value) -> Self {
        let configs = Self::parse_settings_configs(value);
        if configs.is_empty() {
            Self::empty()
        } else {
            Self::new(configs)
        }
    }

    /// Load hook configs from `.claude/hooks/` directories.
    ///
    /// Scans the given directories for executable shell scripts named by event
    /// type (e.g., `pre_tool_use`, `post_tool_use`). Returns an empty vec if
    /// no directories or scripts are found.
    pub fn load_from_directories(dirs: &[std::path::PathBuf]) -> Vec<HookConfig> {
        let mut configs = Vec::new();

        let event_names = [
            "pre_tool_use",
            "post_tool_use",
            "post_tool_use_failure",
            "stop",
            "subagent_start",
            "subagent_stop",
            "init",
            "maintenance",
            "pre_compact",
            "user_prompt_submit",
            "notification",
            "session_start",
            "session_end",
            "permission_request",
            "setup",
            "teammate_idle",
            "task_completed",
            "config_change",
            "worktree_create",
            "worktree_remove",
            "instructions_loaded",
        ];

        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            for name in &event_names {
                let script = dir.join(name);
                if script.is_file() {
                    let event: HookType = match serde_json::from_value(
                        serde_json::Value::String(name.to_string()),
                    ) {
                        Ok(e) => e,
                        Err(_) => continue,
                    };
                    debug!("Discovered hook script: {}", script.display());
                    configs.push(HookConfig {
                        event,
                        command: script.display().to_string(),
                        timeout_ms: default_timeout_ms(),
                        tool_name: None,
                        hook_impl_type: HookImplType::default(),
                        once: false,
                        async_rewake: false,
                    });
                }
            }
        }

        configs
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
                h.tool_name.as_ref().is_none_or(|name| {
                    // Support pipe-separated tool names: "Bash|Write|Edit"
                    name.split('|').any(|n| n.trim() == tool_name)
                })
            })
            .map(|hook| self.run_single_hook(hook, env_vars))
            .collect()
    }

    /// Execute a single hook command with timeout enforcement.
    fn run_single_hook(
        &self,
        hook: &HookConfig,
        env_vars: &HashMap<String, String>,
    ) -> HookResult {
        debug!("Running {} hook: {}", hook.event, hook.command);

        let timeout = Duration::from_millis(hook.timeout_ms);

        let mut cmd = std::process::Command::new("sh");
        cmd.arg("-c")
            .arg(&hook.command)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        // Set environment variables
        for (key, value) in env_vars {
            cmd.env(key, value);
        }

        let result = match cmd.spawn() {
            Ok(mut child) => {
                // Wait with timeout — kill the child if it exceeds the deadline.
                let deadline = std::time::Instant::now() + timeout;
                loop {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            // Process exited — collect output.
                            let stdout = child.stdout.take()
                                .map(|mut r| { let mut s = String::new(); std::io::Read::read_to_string(&mut r, &mut s).ok(); s })
                                .unwrap_or_default();
                            let stderr = child.stderr.take()
                                .map(|mut r| { let mut s = String::new(); std::io::Read::read_to_string(&mut r, &mut s).ok(); s })
                                .unwrap_or_default();
                            let blocking_error = parse_blocking_error(&stdout);
                            break HookResult {
                                hook_type: hook.event.clone(),
                                success: status.success(),
                                stdout,
                                stderr,
                                blocking_error,
                                exit_code: status.code(),
                            };
                        }
                        Ok(None) => {
                            // Still running — check timeout.
                            if std::time::Instant::now() >= deadline {
                                warn!("Hook '{}' timed out after {}ms, killing", hook.command, hook.timeout_ms);
                                let _ = child.kill();
                                let _ = child.wait(); // reap zombie
                                break HookResult {
                                    hook_type: hook.event.clone(),
                                    success: false,
                                    stdout: String::new(),
                                    stderr: format!("Hook timed out after {}ms", hook.timeout_ms),
                                    blocking_error: None,
                                    exit_code: None,
                                };
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Err(e) => {
                            warn!("Hook wait failed: {}", e);
                            break HookResult {
                                hook_type: hook.event.clone(),
                                success: false,
                                stdout: String::new(),
                                stderr: e.to_string(),
                                blocking_error: None,
                                exit_code: None,
                            };
                        }
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_hook(event: HookType, command: &str, tool_name: Option<&str>) -> HookConfig {
        HookConfig {
            event,
            command: command.to_string(),
            timeout_ms: 5_000,
            tool_name: tool_name.map(|s| s.to_string()),
            hook_impl_type: HookImplType::default(),
            once: false,
            async_rewake: false,
        }
    }

    // --- HookType ---

    #[test]
    fn hook_type_pre_tool_use_variant() {
        let h = HookType::PreToolUse;
        assert_eq!(h, HookType::PreToolUse);
        assert_ne!(h, HookType::PostToolUse);
    }

    #[test]
    fn hook_type_post_tool_use_variant() {
        let h = HookType::PostToolUse;
        assert_eq!(h, HookType::PostToolUse);
    }

    #[test]
    fn hook_type_stop_variant() {
        assert_eq!(HookType::Stop, HookType::Stop);
    }

    #[test]
    fn hook_type_init_variant() {
        assert_eq!(HookType::Init, HookType::Init);
    }

    #[test]
    fn hook_type_display() {
        assert_eq!(HookType::PreToolUse.to_string(), "pre_tool_use");
        assert_eq!(HookType::PostToolUse.to_string(), "post_tool_use");
        assert_eq!(HookType::Stop.to_string(), "stop");
        assert_eq!(HookType::Init.to_string(), "init");
        assert_eq!(HookType::PreCompact.to_string(), "pre_compact");
        assert_eq!(HookType::UserPromptSubmit.to_string(), "user_prompt_submit");
    }

    #[test]
    fn hook_type_serde_round_trip() {
        let original = HookType::PostToolUse;
        let serialized = serde_json::to_string(&original).expect("serialize");
        let deserialized: HookType = serde_json::from_str(&serialized).expect("deserialize");
        assert_eq!(original, deserialized);
    }

    // --- HookRunner::empty ---

    #[test]
    fn empty_runner_has_no_hooks_for_any_event() {
        let runner = HookRunner::empty();
        assert!(!runner.has_hooks_for(&HookType::PreToolUse));
        assert!(!runner.has_hooks_for(&HookType::PostToolUse));
        assert!(!runner.has_hooks_for(&HookType::Stop));
    }

    #[test]
    fn empty_runner_run_hooks_returns_empty_vec() {
        let runner = HookRunner::empty();
        let results = runner.run_hooks(&HookType::PreToolUse, &HashMap::new());
        assert!(results.is_empty());
    }

    #[test]
    fn empty_runner_run_tool_hooks_returns_empty_vec() {
        let runner = HookRunner::empty();
        let results = runner.run_tool_hooks(&HookType::PreToolUse, "Bash", &HashMap::new());
        assert!(results.is_empty());
    }

    // --- HookRunner::new ---

    #[test]
    fn new_runner_registers_hooks_by_event() {
        let hook = make_hook(HookType::PreToolUse, "true", None);
        let runner = HookRunner::new(vec![hook]);
        assert!(runner.has_hooks_for(&HookType::PreToolUse));
        assert!(!runner.has_hooks_for(&HookType::PostToolUse));
    }

    #[test]
    fn run_hook_no_op_command_succeeds() {
        let hook = make_hook(HookType::PreToolUse, "true", None);
        let runner = HookRunner::new(vec![hook]);
        let results = runner.run_hooks(&HookType::PreToolUse, &HashMap::new());
        assert_eq!(results.len(), 1);
        assert!(results[0].success);
    }

    #[test]
    fn run_hook_failing_command_returns_failure_result() {
        let hook = make_hook(HookType::Stop, "exit 1", None);
        let runner = HookRunner::new(vec![hook]);
        let results = runner.run_hooks(&HookType::Stop, &HashMap::new());
        assert_eq!(results.len(), 1);
        assert!(!results[0].success);
        assert_eq!(results[0].exit_code, Some(1));
    }

    #[test]
    fn run_tool_hooks_wildcard_no_tool_name_matches_any() {
        // A hook with tool_name = None should match any tool name
        let hook = make_hook(HookType::PreToolUse, "true", None);
        let runner = HookRunner::new(vec![hook]);
        let results = runner.run_tool_hooks(&HookType::PreToolUse, "AnyTool", &HashMap::new());
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn run_tool_hooks_exact_match_filters_correctly() {
        let hook_bash = make_hook(HookType::PreToolUse, "true", Some("Bash"));
        let hook_read = make_hook(HookType::PreToolUse, "true", Some("Read"));
        let runner = HookRunner::new(vec![hook_bash, hook_read]);

        // Only "Bash" hook should fire
        let results = runner.run_tool_hooks(&HookType::PreToolUse, "Bash", &HashMap::new());
        assert_eq!(results.len(), 1);
    }

    #[test]
    fn run_tool_hooks_no_match_returns_empty() {
        let hook = make_hook(HookType::PreToolUse, "true", Some("Bash"));
        let runner = HookRunner::new(vec![hook]);
        let results = runner.run_tool_hooks(&HookType::PreToolUse, "Write", &HashMap::new());
        assert!(results.is_empty());
    }

    // --- HookResult ---

    #[test]
    fn hook_result_is_blocking_when_blocking_error_set() {
        let result = HookResult {
            hook_type: HookType::PreToolUse,
            success: false,
            stdout: String::new(),
            stderr: String::new(),
            blocking_error: Some("Access denied".to_string()),
            exit_code: Some(2),
        };
        assert!(result.is_blocking());
    }

    #[test]
    fn hook_result_is_not_blocking_without_blocking_error() {
        let result = HookResult {
            hook_type: HookType::PostToolUse,
            success: true,
            stdout: String::new(),
            stderr: String::new(),
            blocking_error: None,
            exit_code: Some(0),
        };
        assert!(!result.is_blocking());
    }

    #[test]
    fn hook_blocking_error_parsed_from_json_stdout() {
        let hook = make_hook(
            HookType::PreToolUse,
            r#"echo '{"blockingError": "not allowed"}'"#,
            None,
        );
        let runner = HookRunner::new(vec![hook]);
        let results = runner.run_hooks(&HookType::PreToolUse, &HashMap::new());
        assert_eq!(results.len(), 1);
        assert!(results[0].blocking_error.is_some());
        assert_eq!(results[0].blocking_error.as_deref(), Some("not allowed"));
    }

    #[test]
    fn hook_timeout_kills_slow_command() {
        let hook = HookConfig {
            event: HookType::PreToolUse,
            command: "sleep 10".to_string(),
            timeout_ms: 200, // 200ms timeout — sleep 10 will be killed
            tool_name: None,
            hook_impl_type: HookImplType::default(),
            once: false,
            async_rewake: false,
        };
        let runner = HookRunner::new(vec![hook]);
        let start = std::time::Instant::now();
        let results = runner.run_hooks(&HookType::PreToolUse, &HashMap::new());
        let elapsed = start.elapsed();
        assert_eq!(results.len(), 1);
        assert!(!results[0].success);
        assert!(results[0].stderr.contains("timed out"));
        // Should finish well under 2 seconds (the sleep 10 was killed)
        assert!(elapsed.as_secs() < 2, "Hook took too long: {:?}", elapsed);
    }

    #[test]
    fn hook_fast_command_completes_before_timeout() {
        let hook = HookConfig {
            event: HookType::Init,
            command: "echo fast".to_string(),
            timeout_ms: 5000,
            tool_name: None,
            hook_impl_type: HookImplType::default(),
            once: false,
            async_rewake: false,
        };
        let runner = HookRunner::new(vec![hook]);
        let results = runner.run_hooks(&HookType::Init, &HashMap::new());
        assert_eq!(results.len(), 1);
        assert!(results[0].success);
        assert!(results[0].stdout.contains("fast"));
    }

    #[test]
    fn hook_env_vars_passed_to_command() {
        // Run a hook that echoes an env variable; check the output
        let hook = make_hook(HookType::Init, "echo $TEST_HOOK_VAR", None);
        let runner = HookRunner::new(vec![hook]);
        let mut env = HashMap::new();
        env.insert("TEST_HOOK_VAR".to_string(), "hello_hook".to_string());
        let results = runner.run_hooks(&HookType::Init, &env);
        assert_eq!(results.len(), 1);
        assert!(results[0].stdout.contains("hello_hook"));
    }
}
