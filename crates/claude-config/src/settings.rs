//! 5-tier settings system for Claude Code.
//!
//! Settings are resolved by merging five tiers in ascending priority:
//!
//! 1. **User** — `~/.claude/settings.json`
//! 2. **Project** — `.claude/settings.json` (checked into the repo)
//! 3. **Local** — `.claude/settings.local.json` (git-ignored)
//! 4. **Flag** — CLI flags / programmatic overrides
//! 5. **Policy** — Enterprise policy (highest priority, cannot be overridden)
//!
//! Each tier is optional. Later tiers override earlier ones at the field level.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::dirs;

/// Identifies which tier a setting originates from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingsTier {
    /// User-global settings from `~/.claude/settings.json`.
    User = 0,
    /// Project settings checked into the repository.
    Project = 1,
    /// Local (git-ignored) project settings.
    Local = 2,
    /// CLI flag overrides.
    Flag = 3,
    /// Enterprise policy (immutable).
    Policy = 4,
}

/// Permission mode controlling how tool invocations are authorized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PermissionMode {
    /// Always ask before running tools.
    #[default]
    Default,
    /// Allow pre-approved tools automatically.
    AllowApproved,
    /// Plan-only mode — no tool execution.
    Plan,
    /// Full auto-accept (requires explicit opt-in).
    Full,
}

/// Terminal theme hint used for TUI rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    LightHighContrast,
    DarkHighContrast,
    DarkAnsi,
    LightAnsi,
    Auto,
}

/// Editor mode preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum EditorMode {
    #[default]
    Normal,
    Vim,
    Emacs,
}

/// The complete settings structure.
///
/// Every field is optional so that partial tier files can be deserialized and
/// merged without requiring all fields to be present.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    // ── Appearance ──────────────────────────────────────────
    /// Terminal color theme.
    pub theme: Option<Theme>,

    /// Editor keybinding mode.
    pub editor_mode: Option<EditorMode>,

    /// Preferred shell for command execution.
    pub preferred_shell: Option<String>,

    /// Override default shell for hooks (JS parity: `defaultShell`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_shell: Option<String>,

    // ── Behavior ────────────────────────────────────────────
    /// Enable auto-compact when context window is nearly full.
    pub auto_compact_enabled: Option<bool>,

    /// Threshold (0.0–1.0) at which auto-compact triggers.
    pub auto_compact_threshold: Option<f64>,

    /// Enable verbose logging output.
    pub verbose: Option<bool>,

    /// Enable fast mode (skip thinking, use smaller model).
    pub fast_mode: Option<bool>,

    /// Enable extended thinking for the model.
    pub thinking_enabled: Option<bool>,

    /// Budget tokens for extended thinking.
    pub thinking_budget: Option<u32>,

    /// Enable file checkpointing for undo support.
    pub file_checkpointing_enabled: Option<bool>,

    /// Default permission mode for tool execution.
    pub default_permission_mode: Option<PermissionMode>,

    /// Custom API endpoint URL.
    pub api_base_url: Option<String>,

    /// Model to use (overrides default).
    pub model: Option<String>,

    /// Small/fast model for lightweight tasks.
    pub small_model: Option<String>,

    /// Sampling temperature (0.0-1.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f64>,

    // ── Permissions & Allowlists ────────────────────────────
    /// Allowed tools (glob patterns, e.g. `["Bash(*)", "Read"]`).
    pub allowed_tools: Option<Vec<String>>,

    /// Denied tools (glob patterns).
    pub denied_tools: Option<Vec<String>>,

    /// Shell commands that are pre-approved.
    pub allowed_commands: Option<Vec<String>>,

    /// MCP servers allowed to connect.
    pub allowed_mcp_servers: Option<Vec<String>>,

    // ── File & Directory Rules ──────────────────────────────
    /// Glob patterns for files to ignore.
    pub ignore_patterns: Option<Vec<String>>,

    /// Additional CLAUDE.md include paths.
    pub include_paths: Option<Vec<String>>,

    /// If true, @include directives in CLAUDE.md files may reference files
    /// outside the project root directory. Defaults to false for security.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude_md_external_includes_approved: Option<bool>,

    /// Glob patterns for CLAUDE.md files to exclude from discovery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude_md_excludes: Option<Vec<String>>,

    // ── Editor ─────────────────────────────────────────────
    /// Disable syntax highlighting in output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub syntax_highlighting_disabled: Option<bool>,

    /// External diff tool to use.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_tool: Option<String>,

    // ── Concurrency & Limits ──────────────────────────────
    /// Maximum number of turns in a single conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_turns: Option<u32>,

    /// Maximum number of tokens in model output per turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,

    /// Budget tokens allocated for extended thinking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking_budget_tokens: Option<u32>,

    /// Maximum number of tools to run concurrently.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_tool_concurrency: Option<u32>,

    /// Milliseconds before a tool call times out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_timeout_ms: Option<u64>,

    // ── Output & Locale ───────────────────────────────────
    /// Output style preference (e.g. "concise", "verbose", "json").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_style: Option<String>,

    /// Output format for non-interactive mode: "text", "json", "streaming-json".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_format: Option<String>,

    /// Force JSON output mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub json_output: Option<bool>,

    /// Print token usage / cost stats after each response.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub print_stats: Option<bool>,

    /// Language / locale preference (e.g. "en", "ja").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,

    // ── Auto-update ───────────────────────────────────────
    /// Auto-update channel (e.g. "stable", "beta", "nightly").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_updates_channel: Option<String>,

    /// Disable automatic update checks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_check_disabled: Option<bool>,

    // ── Remote & Collaboration ────────────────────────────
    /// Remote control behavior at startup (e.g. "prompt", "allow", "deny").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_control_at_startup: Option<String>,

    /// Teammate mode (e.g. "enabled", "disabled").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub teammate_mode: Option<String>,

    // ── Hooks ─────────────────────────────────────────────
    /// Custom hooks configuration (freeform JSON).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hooks: Option<serde_json::Value>,

    // ── Telemetry & Privacy ─────────────────────────────────
    /// Rate for feedback survey prompts (0.0-1.0).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_survey_rate: Option<f64>,

    /// Disable telemetry / stats collection.
    pub disable_telemetry: Option<bool>,

    /// Alias for disable_telemetry (JS parity: `telemetryDisabled`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub telemetry_disabled: Option<bool>,

    /// Disable sending error reports.
    pub disable_error_reporting: Option<bool>,

    // ── Advanced ────────────────────────────────────────────
    /// Ordered list of model IDs to try in fallback sequence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_fallback_chain: Option<Vec<String>>,

    /// Additional environment variables injected into tool execution.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<HashMap<String, String>>,

    /// Include "Co-Authored-By: Claude" in commit messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_co_authored_by: Option<bool>,

    /// Number of days after which old sessions are cleaned up.
    #[serde(skip_serializing_if = "Option::is_none", rename = "cleanupPeriodDays")]
    pub cleanup_period_days: Option<u32>,

    /// Override the data directory path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_dir_override: Option<String>,

    /// Custom system prompt prepended to all conversations.
    pub custom_system_prompt: Option<String>,

    /// Custom instructions appended after CLAUDE.md context.
    pub custom_instructions: Option<String>,

    /// Maximum turns in auto-accept mode before pausing.
    pub max_auto_turns: Option<u32>,

    /// Maximum file size (bytes) to read.
    pub max_file_read_size: Option<u64>,

    /// Enable notification sounds.
    pub notifications_enabled: Option<bool>,

    /// Enable rich markdown rendering in output.
    pub rich_rendering_enabled: Option<bool>,

    /// Enable auto-update checks.
    pub auto_update_enabled: Option<bool>,

    /// Token warning threshold (0.0–1.0).
    pub token_warning_threshold: Option<f64>,

    /// MCP server configurations.
    pub mcp_servers: Option<HashMap<String, serde_json::Value>>,

    // ── Performance ────────────────────────────────────────
    /// Effort level: "low", "medium", "high", "max".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_level: Option<String>,

    /// Always enable extended thinking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub always_thinking_enabled: Option<bool>,

    /// Show summaries of thinking output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_thinking_summaries: Option<bool>,

    /// Per-session opt-in for fast mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast_mode_per_session_opt_in: Option<bool>,

    // ── Auto Features ────────────────────────────────────
    /// Enable automatic memory persistence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_memory_enabled: Option<bool>,

    /// Enable background memory consolidation (auto-dream).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_dream_enabled: Option<bool>,

    /// Directory for auto-memory storage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_memory_directory: Option<String>,

    /// Maximum characters to store in a single memory file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_max_chars: Option<u32>,

    /// Store memory/session files in the project directory (`.claude/memory/`)
    /// instead of the global directory (`~/.claude/projects/{hash}/memory/`).
    /// Enables portable, git-trackable memory.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_local: Option<bool>,

    /// Enable prompt suggestions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_suggestion_enabled: Option<bool>,

    // ── Security ─────────────────────────────────────────
    /// Skip the permission prompt in dangerous mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_dangerous_mode_permission_prompt: Option<bool>,

    /// Only allow managed permission rules (enterprise).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_managed_permission_rules_only: Option<bool>,

    /// Restrict customization to plugins only (managed/admin setting).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strict_plugin_only_customization: Option<bool>,

    // ── Plans ────────────────────────────────────────────
    /// Directory for plan files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plans_directory: Option<String>,

    /// Show "clear context" option when accepting plans.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_clear_context_on_plan_accept: Option<bool>,

    // ── Auto-mode (auto-accept) ───────────────────────────
    /// Tool patterns automatically allowed in auto-mode (e.g. `["Bash(git *)"]`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_mode_allow: Option<Vec<String>>,

    /// Tool patterns denied in auto-mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_mode_deny: Option<Vec<String>>,

    /// Environment name hint for auto-mode (e.g. "ci", "local").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_mode_environment: Option<String>,

    // ── Plugins ──────────────────────────────────────────
    /// Per-plugin configuration keyed by plugin name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_configs: Option<HashMap<String, serde_json::Value>>,

    /// Plugin names to block from loading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin_blocklist: Option<Vec<String>>,

    // ── Display ──────────────────────────────────────────
    /// Terminal width in columns (overrides auto-detection).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal_width: Option<u32>,

    /// Disable all ANSI color output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disable_colors: Option<bool>,

    /// Enable REPL bridge mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repl_bridge_enabled: Option<bool>,

    /// Brief-only output mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief_only: Option<bool>,

    /// Syntax highlighting color theme name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub syntax_highlighting_theme: Option<String>,

    /// Diff display mode: "terminal", "auto".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff_display_mode: Option<String>,

    // ── Keybindings ──────────────────────────────────────
    /// Enable vim keybindings in the input area.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vim_mode: Option<bool>,

    // ── Edit behavior ────────────────────────────────────
    /// Automatically accept all file edit proposals without prompting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_accept_edits: Option<bool>,

    // ── Agent ────────────────────────────────────────────
    /// Custom agent configuration (freeform JSON).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<serde_json::Value>,

    /// Default model for agent mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_agent_model: Option<String>,

    /// Maximum concurrency for batch operations.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_concurrency: Option<u32>,

    // ── Enterprise ───────────────────────────────────────
    /// Company-wide announcements to display.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub company_announcements: Option<Vec<String>>,

    /// Custom API key response overrides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_api_key_responses: Option<HashMap<String, String>>,

    /// Managed MCP server configurations (enterprise).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed_mcp_servers: Option<HashMap<String, serde_json::Value>>,

    // ── Remote ───────────────────────────────────────────
    /// Default to remote session mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_session_default: Option<bool>,

    /// Sparse checkout paths for worktrees.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree_sparse_paths: Option<Vec<String>>,

    // ── Token efficiency ─────────────────────────────────
    /// Token-saver output mode: compress large bash output to first+last 500 chars.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_saver: Option<bool>,

    /// Token saver enabled (alias for token_saver, JS parity).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_saver_enabled: Option<bool>,

    // ── Feature flags ─────────────────────────────────
    /// Enable streaming tool execution (CC_FEATURE_STREAMING_TOOL_EXEC).
    /// Currently always-on in the agent loop; this flag is parsed for
    /// forward-compatibility but does not gate the feature at runtime yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_streaming_tool_execution: Option<bool>,

    /// Enable new permissions UI (CC_FEATURE_NEW_PERMS_UI).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_new_permissions_ui: Option<bool>,

    /// Enable compact mode (CC_FEATURE_COMPACT).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_compact_mode: Option<bool>,

    /// Enable MCP (CC_FEATURE_MCP; defaults to true).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_mcp_enabled: Option<bool>,

    // ── Channels ─────────────────────────────────────────
    /// Enable MCP channels feature (Teams/Enterprise policy).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels_enabled: Option<bool>,

    /// Enable token saver feature flag (CC_FEATURE_TOKEN_SAVER).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_token_saver: Option<bool>,

    /// Enable Linux sandbox (CC_FEATURE_LINUX_SANDBOX).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_linux_sandbox: Option<bool>,

    /// Catch-all for unknown / future settings.
    #[serde(flatten)]
    pub extra: HashMap<String, serde_json::Value>,
}

impl Settings {
    /// Returns `true` if any field in this `Settings` is set (non-`None`).
    ///
    /// Used to detect whether a tier produced any actual overrides.
    pub fn has_any_field_set(&self) -> bool {
        self.theme.is_some()
            || self.editor_mode.is_some()
            || self.preferred_shell.is_some()
            || self.auto_compact_enabled.is_some()
            || self.auto_compact_threshold.is_some()
            || self.verbose.is_some()
            || self.fast_mode.is_some()
            || self.thinking_enabled.is_some()
            || self.thinking_budget.is_some()
            || self.file_checkpointing_enabled.is_some()
            || self.default_permission_mode.is_some()
            || self.api_base_url.is_some()
            || self.model.is_some()
            || self.small_model.is_some()
            || self.allowed_tools.is_some()
            || self.denied_tools.is_some()
            || self.allowed_commands.is_some()
            || self.allowed_mcp_servers.is_some()
            || self.ignore_patterns.is_some()
            || self.include_paths.is_some()
            || self.claude_md_excludes.is_some()
            || self.disable_telemetry.is_some()
            || self.disable_error_reporting.is_some()
            || self.custom_system_prompt.is_some()
            || self.custom_instructions.is_some()
            || self.max_auto_turns.is_some()
            || self.max_file_read_size.is_some()
            || self.notifications_enabled.is_some()
            || self.rich_rendering_enabled.is_some()
            || self.auto_update_enabled.is_some()
            || self.token_warning_threshold.is_some()
            || self.syntax_highlighting_disabled.is_some()
            || self.diff_tool.is_some()
            || self.max_turns.is_some()
            || self.max_tool_concurrency.is_some()
            || self.output_style.is_some()
            || self.language.is_some()
            || self.auto_updates_channel.is_some()
            || self.remote_control_at_startup.is_some()
            || self.teammate_mode.is_some()
            || self.hooks.is_some()
            || self.mcp_servers.is_some()
            || self.effort_level.is_some()
            || self.always_thinking_enabled.is_some()
            || self.show_thinking_summaries.is_some()
            || self.fast_mode_per_session_opt_in.is_some()
            || self.auto_memory_enabled.is_some()
            || self.auto_memory_directory.is_some()
            || self.workspace_local.is_some()
            || self.prompt_suggestion_enabled.is_some()
            || self.skip_dangerous_mode_permission_prompt.is_some()
            || self.allowed_managed_permission_rules_only.is_some()
            || self.plans_directory.is_some()
            || self.plugin_configs.is_some()
            || self.plugin_blocklist.is_some()
            || self.repl_bridge_enabled.is_some()
            || self.brief_only.is_some()
            || self.syntax_highlighting_theme.is_some()
            || self.diff_display_mode.is_some()
            || self.agent.is_some()
            || self.default_agent_model.is_some()
            || self.batch_concurrency.is_some()
            || self.company_announcements.is_some()
            || self.custom_api_key_responses.is_some()
            || self.managed_mcp_servers.is_some()
            || self.remote_session_default.is_some()
            || self.token_saver.is_some()
            || self.feature_streaming_tool_execution.is_some()
            || self.feature_new_permissions_ui.is_some()
            || self.feature_compact_mode.is_some()
            || self.feature_mcp_enabled.is_some()
            || self.feature_token_saver.is_some()
            || self.feature_linux_sandbox.is_some()
            || self.vim_mode.is_some()
            || self.auto_accept_edits.is_some()
            || self.terminal_width.is_some()
            || self.disable_colors.is_some()
            || self.max_output_tokens.is_some()
            || self.thinking_budget_tokens.is_some()
            || self.tool_timeout_ms.is_some()
            || self.memory_max_chars.is_some()
            || self.telemetry_disabled.is_some()
            || self.update_check_disabled.is_some()
            || self.output_format.is_some()
            || self.json_output.is_some()
            || self.print_stats.is_some()
            || self.include_co_authored_by.is_some()
            || self.data_dir_override.is_some()
            || self.model_fallback_chain.is_some()
            || self.environment.is_some()
            || self.auto_mode_allow.is_some()
            || self.auto_mode_deny.is_some()
            || self.auto_mode_environment.is_some()
            || !self.extra.is_empty()
    }

    /// Merges `other` into `self`. Fields present in `other` override those
    /// in `self`.
    ///
    /// - Scalar/option fields: higher tier wins (replace).
    /// - Array fields (permission rules, patterns): concatenate rather than replace.
    /// - Object fields (`mcp_servers`, `extra`): deep merge.
    pub fn merge(&mut self, other: &Settings) {
        macro_rules! merge_field {
            ($field:ident) => {
                if other.$field.is_some() {
                    self.$field = other.$field.clone();
                }
            };
        }

        macro_rules! merge_array {
            ($field:ident) => {
                if let Some(ref other_vec) = other.$field {
                    match self.$field {
                        Some(ref mut existing) => {
                            for item in other_vec {
                                if !existing.contains(item) {
                                    existing.push(item.clone());
                                }
                            }
                        }
                        None => {
                            self.$field = Some(other_vec.clone());
                        }
                    }
                }
            };
        }

        // Scalar / replace fields.
        merge_field!(theme);
        merge_field!(editor_mode);
        merge_field!(preferred_shell);
        merge_field!(auto_compact_enabled);
        merge_field!(auto_compact_threshold);
        merge_field!(verbose);
        merge_field!(fast_mode);
        merge_field!(thinking_enabled);
        merge_field!(thinking_budget);
        merge_field!(file_checkpointing_enabled);
        merge_field!(default_permission_mode);
        merge_field!(api_base_url);
        merge_field!(model);
        merge_field!(small_model);
        merge_field!(disable_telemetry);
        merge_field!(disable_error_reporting);
        merge_field!(custom_system_prompt);
        merge_field!(custom_instructions);
        merge_field!(max_auto_turns);
        merge_field!(max_file_read_size);
        merge_field!(notifications_enabled);
        merge_field!(rich_rendering_enabled);
        merge_field!(auto_update_enabled);
        merge_field!(token_warning_threshold);
        merge_field!(syntax_highlighting_disabled);
        merge_field!(diff_tool);
        merge_field!(max_turns);
        merge_field!(max_tool_concurrency);
        merge_field!(output_style);
        merge_field!(language);
        merge_field!(auto_updates_channel);
        merge_field!(remote_control_at_startup);
        merge_field!(teammate_mode);
        merge_field!(hooks);
        merge_field!(effort_level);
        merge_field!(always_thinking_enabled);
        merge_field!(show_thinking_summaries);
        merge_field!(fast_mode_per_session_opt_in);
        merge_field!(auto_memory_enabled);
        merge_field!(auto_memory_directory);
        merge_field!(workspace_local);
        merge_field!(prompt_suggestion_enabled);
        merge_field!(skip_dangerous_mode_permission_prompt);
        merge_field!(allowed_managed_permission_rules_only);
        merge_field!(plans_directory);
        merge_field!(repl_bridge_enabled);
        merge_field!(brief_only);
        merge_field!(syntax_highlighting_theme);
        merge_field!(diff_display_mode);
        merge_field!(agent);
        merge_field!(default_agent_model);
        merge_field!(batch_concurrency);
        merge_field!(remote_session_default);
        merge_field!(token_saver);
        merge_field!(feature_streaming_tool_execution);
        merge_field!(feature_new_permissions_ui);
        merge_field!(feature_compact_mode);
        merge_field!(feature_mcp_enabled);
        merge_field!(feature_token_saver);
        merge_field!(feature_linux_sandbox);
        merge_field!(vim_mode);
        merge_field!(auto_accept_edits);
        merge_field!(terminal_width);
        merge_field!(disable_colors);
        merge_field!(max_output_tokens);
        merge_field!(thinking_budget_tokens);
        merge_field!(tool_timeout_ms);
        merge_field!(memory_max_chars);
        merge_field!(telemetry_disabled);
        merge_field!(update_check_disabled);
        merge_field!(output_format);
        merge_field!(json_output);
        merge_field!(print_stats);
        merge_field!(include_co_authored_by);
        merge_field!(data_dir_override);
        merge_field!(auto_mode_environment);

        // Array fields — concatenate, deduplicating entries.
        merge_array!(allowed_tools);
        merge_array!(denied_tools);
        merge_array!(allowed_commands);
        merge_array!(allowed_mcp_servers);
        merge_array!(ignore_patterns);
        merge_array!(include_paths);
        merge_array!(claude_md_excludes);
        merge_array!(plugin_blocklist);
        merge_array!(company_announcements);
        merge_array!(model_fallback_chain);
        merge_array!(auto_mode_allow);
        merge_array!(auto_mode_deny);

        // Deep merge mcp_servers (object).
        if let Some(ref other_servers) = other.mcp_servers {
            let servers = self.mcp_servers.get_or_insert_with(HashMap::new);
            for (k, v) in other_servers {
                if let (Some(existing_obj), serde_json::Value::Object(other_map)) =
                    (servers.get_mut(k).and_then(|e| e.as_object_mut()), v)
                {
                    // Deep merge the server config objects.
                    for (ik, iv) in other_map {
                        existing_obj.insert(ik.clone(), iv.clone());
                    }
                } else {
                    servers.insert(k.clone(), v.clone());
                }
            }
        }

        // Deep merge plugin_configs (object).
        if let Some(ref other_configs) = other.plugin_configs {
            let configs = self.plugin_configs.get_or_insert_with(HashMap::new);
            for (k, v) in other_configs {
                configs.insert(k.clone(), v.clone());
            }
        }

        // Deep merge custom_api_key_responses (object).
        if let Some(ref other_responses) = other.custom_api_key_responses {
            let responses = self.custom_api_key_responses.get_or_insert_with(HashMap::new);
            for (k, v) in other_responses {
                responses.insert(k.clone(), v.clone());
            }
        }

        // Deep merge environment (string-string map).
        if let Some(ref other_env) = other.environment {
            let env = self.environment.get_or_insert_with(HashMap::new);
            for (k, v) in other_env {
                env.insert(k.clone(), v.clone());
            }
        }

        // Deep merge managed_mcp_servers (object).
        if let Some(ref other_managed) = other.managed_mcp_servers {
            let managed = self.managed_mcp_servers.get_or_insert_with(HashMap::new);
            for (k, v) in other_managed {
                if let (Some(existing_obj), serde_json::Value::Object(other_map)) =
                    (managed.get_mut(k).and_then(|e| e.as_object_mut()), v)
                {
                    for (ik, iv) in other_map {
                        existing_obj.insert(ik.clone(), iv.clone());
                    }
                } else {
                    managed.insert(k.clone(), v.clone());
                }
            }
        }

        // Deep merge extra fields.
        for (k, v) in &other.extra {
            if let (Some(existing_obj), serde_json::Value::Object(other_map)) =
                (self.extra.get_mut(k).and_then(|e| e.as_object_mut()), v)
            {
                for (ik, iv) in other_map {
                    existing_obj.insert(ik.clone(), iv.clone());
                }
            } else {
                self.extra.insert(k.clone(), v.clone());
            }
        }
    }

    /// Loads settings from a JSON file. Returns `Ok(None)` if the file does
    /// not exist.
    pub fn load_from_file(path: &Path) -> Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read settings file: {}", path.display()))?;
        let settings: Settings = serde_json::from_str(&content)
            .with_context(|| format!("failed to parse settings file: {}", path.display()))?;
        Ok(Some(settings))
    }

    /// Save just the model preference to the user settings file.
    ///
    /// Reads the existing user settings (if any), updates the `model` field,
    /// and writes back. This avoids needing the full SettingsManager.
    pub fn save_model_preference(model: &str) -> Result<()> {
        let path = dirs::settings_file();
        let mut settings = if path.exists() {
            Settings::load_from_file(&path)?.unwrap_or_default()
        } else {
            Settings::default()
        };
        settings.model = Some(model.to_string());
        settings.save_to_file(&path)
    }

    /// Writes settings to a JSON file (pretty-printed).
    pub fn save_to_file(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .context("failed to serialize settings")?;
        std::fs::write(path, json)
            .with_context(|| format!("failed to write settings file: {}", path.display()))?;
        Ok(())
    }
}

/// Manages the 5-tier settings hierarchy.
///
/// Call [`SettingsManager::load`] to read and merge all tiers for a given
/// project working directory.
#[derive(Debug, Clone)]
pub struct SettingsManager {
    /// The final merged settings.
    pub merged: Settings,
    /// Individual tier values, for introspection.
    pub tiers: Vec<(SettingsTier, PathBuf, Settings)>,
    /// Working directory used for project/local tier resolution.
    pub cwd: PathBuf,
}

impl SettingsManager {
    /// Loads and merges all settings tiers for the given working directory.
    ///
    /// Merge order (lowest to highest priority):
    /// 1. User — `~/.claude/settings.json`
    /// 2. Project — `.claude/settings.json` (checked into repo)
    /// 3. Local — `.claude/settings.local.json` (git-ignored)
    /// 4. Flag — `CC_FEATURE_*` environment variables
    /// 5. Policy — `~/.claude/managed-settings.json` (enterprise/admin)
    pub fn load(cwd: &Path) -> Result<Self> {
        let mut tiers: Vec<(SettingsTier, PathBuf, Settings)> = Vec::new();
        let mut merged = Settings::default();

        // Tier 1 (lowest): User
        let user_path = dirs::settings_file();
        if let Some(s) = Settings::load_from_file(&user_path)? {
            debug!("loaded user settings from {}", user_path.display());
            merged.merge(&s);
            tiers.push((SettingsTier::User, user_path, s));
        }

        // Tier 2: Project (checked into repo)
        let project_path = dirs::project_repo_settings_file(cwd);
        if let Some(s) = Settings::load_from_file(&project_path)? {
            debug!("loaded project settings from {}", project_path.display());
            merged.merge(&s);
            tiers.push((SettingsTier::Project, project_path, s));
        }

        // Tier 3: Local (git-ignored)
        let local_path = dirs::local_settings_file(cwd);
        if let Some(s) = Settings::load_from_file(&local_path)? {
            debug!("loaded local settings from {}", local_path.display());
            merged.merge(&s);
            tiers.push((SettingsTier::Local, local_path, s));
        }

        // Tier 4: Flag — read CC_FEATURE_* environment variables.
        let flag_settings = Self::load_feature_flags();
        if flag_settings.has_any_field_set() {
            debug!("loaded feature flag overrides from CC_FEATURE_* env vars");
            merged.merge(&flag_settings);
            tiers.push((
                SettingsTier::Flag,
                PathBuf::from("<env:CC_FEATURE_*>"),
                flag_settings,
            ));
        }

        // Tier 5 (highest): Policy — enterprise managed settings.
        let policy_path = dirs::claude_dir().join("managed-settings.json");
        if let Some(s) = Settings::load_from_file(&policy_path)? {
            debug!("loaded policy settings from {}", policy_path.display());
            merged.merge(&s);
            tiers.push((SettingsTier::Policy, policy_path, s));
        }

        Ok(Self {
            merged,
            tiers,
            cwd: cwd.to_path_buf(),
        })
    }

    /// Reads `CC_FEATURE_*` environment variables and maps them to settings
    /// fields.
    ///
    /// Recognized variables:
    /// - `CC_FEATURE_VERBOSE` — `"1"` / `"true"` enables verbose mode
    /// - `CC_FEATURE_FAST_MODE` — enables fast mode
    /// - `CC_FEATURE_THINKING` — enables extended thinking
    /// - `CC_FEATURE_AUTO_COMPACT` — enables auto-compact
    /// - `CC_FEATURE_FILE_CHECKPOINTING` — enables file checkpointing
    /// - `CC_FEATURE_TELEMETRY_DISABLED` — disables telemetry
    fn load_feature_flags() -> Settings {
        let mut s = Settings::default();

        fn env_bool(name: &str) -> Option<bool> {
            std::env::var(name).ok().map(|v| {
                matches!(v.as_str(), "1" | "true" | "yes" | "on")
            })
        }

        s.verbose = env_bool("CC_FEATURE_VERBOSE");
        s.fast_mode = env_bool("CC_FEATURE_FAST_MODE");
        s.thinking_enabled = env_bool("CC_FEATURE_THINKING");
        s.auto_compact_enabled = env_bool("CC_FEATURE_AUTO_COMPACT");
        s.file_checkpointing_enabled = env_bool("CC_FEATURE_FILE_CHECKPOINTING");
        s.disable_telemetry = env_bool("CC_FEATURE_TELEMETRY_DISABLED");

        // Extended feature flags.
        s.feature_streaming_tool_execution = env_bool("CC_FEATURE_STREAMING_TOOL_EXEC");
        s.feature_new_permissions_ui = env_bool("CC_FEATURE_NEW_PERMS_UI");
        s.feature_compact_mode = env_bool("CC_FEATURE_COMPACT");
        // MCP is enabled by default; the env var can explicitly disable it.
        s.feature_mcp_enabled = std::env::var("CC_FEATURE_MCP").ok().map(|v| {
            matches!(v.as_str(), "1" | "true" | "yes" | "on")
        });
        s.feature_token_saver = env_bool("CC_FEATURE_TOKEN_SAVER");
        s.feature_linux_sandbox = env_bool("CC_FEATURE_LINUX_SANDBOX");

        // Input / keybinding env vars.
        s.vim_mode = env_bool("CLAUDE_VIM_MODE");
        s.auto_accept_edits = env_bool("CLAUDE_AUTO_ACCEPT");

        // Additional env var overrides (JS parity).
        if let Ok(v) = std::env::var("CLAUDE_MAX_TURNS") {
            s.max_turns = v.parse().ok();
        }
        if let Ok(v) = std::env::var("CLAUDE_MAX_OUTPUT_TOKENS") {
            s.max_output_tokens = v.parse().ok();
        }
        if let Ok(v) = std::env::var("CLAUDE_TOOL_TIMEOUT_MS") {
            s.tool_timeout_ms = v.parse().ok();
        }
        s.auto_memory_enabled = env_bool("CLAUDE_AUTO_MEMORY_ENABLED");
        s.workspace_local = env_bool("CLAUDERUST_WORKSPACE_LOCAL");
        if let Ok(v) = std::env::var("CLAUDE_OUTPUT_FORMAT") {
            s.output_format = Some(v);
        }
        s.telemetry_disabled = env_bool("CLAUDE_TELEMETRY_DISABLED");

        s
    }

    /// Applies CLI flag overrides on top of the currently merged settings.
    pub fn apply_flags(&mut self, flags: Settings) {
        self.merged.merge(&flags);
        self.tiers.push((
            SettingsTier::Flag,
            PathBuf::from("<flags>"),
            flags,
        ));
    }

    /// Reloads all tiers from disk and re-merges.
    pub fn reload(&mut self) -> Result<()> {
        let new = Self::load(&self.cwd)?;
        // Preserve any flag overrides from the old manager.
        let flags: Vec<_> = self
            .tiers
            .iter()
            .filter(|(t, _, _)| *t == SettingsTier::Flag)
            .cloned()
            .collect();

        *self = new;
        for (tier, path, s) in flags {
            self.merged.merge(&s);
            self.tiers.push((tier, path, s));
        }
        Ok(())
    }

    /// Returns the effective value of a boolean setting, falling back to
    /// `default` if unset across all tiers.
    pub fn get_bool<F>(&self, accessor: F, default: bool) -> bool
    where
        F: Fn(&Settings) -> Option<bool>,
    {
        accessor(&self.merged).unwrap_or(default)
    }

    /// Saves the user-tier settings back to disk.
    pub fn save_user_settings(&self) -> Result<()> {
        if let Some((_, path, settings)) = self
            .tiers
            .iter()
            .find(|(t, _, _)| *t == SettingsTier::User)
        {
            settings.save_to_file(path)?;
        } else {
            // No user tier loaded yet — save current merged as user tier.
            warn!("no user settings tier found; saving merged settings as user tier");
            self.merged.save_to_file(&dirs::settings_file())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_overrides_scalar_fields() {
        let mut base = Settings::default();
        base.verbose = Some(false);
        base.theme = Some(Theme::Dark);

        let overlay = Settings {
            verbose: Some(true),
            ..Default::default()
        };

        base.merge(&overlay);
        assert_eq!(base.verbose, Some(true));
        assert_eq!(base.theme, Some(Theme::Dark));
    }

    #[test]
    fn merge_concatenates_array_fields() {
        let mut base = Settings::default();
        base.allowed_tools = Some(vec!["Bash(*)".into(), "Read".into()]);

        let overlay = Settings {
            allowed_tools: Some(vec!["Read".into(), "Write".into()]),
            ..Default::default()
        };

        base.merge(&overlay);

        let tools = base.allowed_tools.unwrap();
        // "Read" should not be duplicated; "Write" should be appended.
        assert_eq!(tools, vec!["Bash(*)".to_string(), "Read".to_string(), "Write".to_string()]);
    }

    #[test]
    fn merge_concatenates_ignore_patterns() {
        let mut base = Settings::default();
        base.ignore_patterns = Some(vec!["*.log".into()]);

        let overlay = Settings {
            ignore_patterns: Some(vec!["*.tmp".into()]),
            ..Default::default()
        };

        base.merge(&overlay);
        let patterns = base.ignore_patterns.unwrap();
        assert_eq!(patterns, vec!["*.log".to_string(), "*.tmp".to_string()]);
    }

    #[test]
    fn merge_deep_merges_mcp_servers() {
        let mut base = Settings::default();
        let mut servers = HashMap::new();
        servers.insert(
            "server-a".to_string(),
            serde_json::json!({"url": "http://a", "enabled": true}),
        );
        base.mcp_servers = Some(servers);

        let mut overlay_servers = HashMap::new();
        overlay_servers.insert(
            "server-a".to_string(),
            serde_json::json!({"timeout": 30}),
        );
        overlay_servers.insert(
            "server-b".to_string(),
            serde_json::json!({"url": "http://b"}),
        );
        let overlay = Settings {
            mcp_servers: Some(overlay_servers),
            ..Default::default()
        };

        base.merge(&overlay);

        let merged_servers = base.mcp_servers.unwrap();
        // server-a should have all three keys.
        let a = merged_servers.get("server-a").unwrap().as_object().unwrap();
        assert_eq!(a.get("url").unwrap(), "http://a");
        assert_eq!(a.get("enabled").unwrap(), true);
        assert_eq!(a.get("timeout").unwrap(), 30);
        // server-b should be added.
        assert!(merged_servers.contains_key("server-b"));
    }

    #[test]
    fn merge_sets_array_when_base_is_none() {
        let mut base = Settings::default();
        assert!(base.allowed_tools.is_none());

        let overlay = Settings {
            allowed_tools: Some(vec!["Bash(*)".into()]),
            ..Default::default()
        };

        base.merge(&overlay);
        assert_eq!(base.allowed_tools, Some(vec!["Bash(*)".to_string()]));
    }

    #[test]
    fn has_any_field_set_default_is_false() {
        assert!(!Settings::default().has_any_field_set());
    }

    #[test]
    fn has_any_field_set_detects_set_field() {
        let mut s = Settings::default();
        s.verbose = Some(true);
        assert!(s.has_any_field_set());
    }

    #[test]
    fn settings_roundtrip_json() {
        let mut s = Settings::default();
        s.verbose = Some(true);
        s.theme = Some(Theme::Light);
        s.allowed_tools = Some(vec!["Bash(*)".into(), "Read".into()]);

        let json = serde_json::to_string_pretty(&s).unwrap();
        let deserialized: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.verbose, Some(true));
        assert_eq!(deserialized.theme, Some(Theme::Light));
        assert_eq!(
            deserialized.allowed_tools,
            Some(vec!["Bash(*)".into(), "Read".into()])
        );
    }
}
