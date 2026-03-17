# 08 — Telemetry & Feature Flag System

> Reverse-engineered from Claude Code v2.1.75 bundle (`cli.js`, ~14,814 lines minified ESM).
> Build time: 2026-03-13T15:49:35Z

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [Telemetry Dispatch](#2-telemetry-dispatch)
3. [Event Catalog (614 unique events)](#3-event-catalog)
4. [GrowthBook Feature Flags (77 flags)](#4-growthbook-feature-flags)
5. [Dynamic Configs (4 configs)](#5-dynamic-configs)
6. [Statsig Cache](#6-statsig-cache)
7. [Error Reporting](#7-error-reporting)
8. [Debug Logging](#8-debug-logging)
9. [Usage / Cost Tracking](#9-usage--cost-tracking)
10. [Update Checking](#10-update-checking)
11. [Privacy & Opt-Out](#11-privacy--opt-out)

---

## 1. Architecture Overview

Claude Code uses a **dual telemetry system**:

| Layer | Service | Purpose |
|-------|---------|---------|
| Feature flags | **GrowthBook** (remote eval) | A/B testing, feature gating, experiments |
| Event logging | **1P (First-Party) via OpenTelemetry** | Analytics events sent to `https://api.anthropic.com/api/claude_code/metrics` |
| Structured diagnostics | **d1()** local file logger | Written to `CLAUDE_CODE_DIAGNOSTICS_FILE` |
| Error reporting | **z6()** | Errors queued to the same OTel pipeline |
| Debug logging | **k()** | Written to `~/.claude/debug/{session-id}.txt` |

**Statsig is used as the client SDK** for GrowthBook feature evaluation (the cache files are Statsig-formatted), but the actual feature flag definitions come from GrowthBook's remote evaluation endpoint at `https://api.anthropic.com/` (or `CLAUDE_CODE_GB_BASE_URL`).

### Key Functions (Minified Names)

| Minified | Purpose |
|----------|---------|
| `d(eventName, payload)` | Dispatch a telemetry event |
| `M8(flagName, default)` | Read a feature flag value (any type) |
| `CY(flagName)` | Read a boolean feature flag |
| `tE1(flagName)` | Async boolean feature flag check |
| `JE(configName, default)` | Read a dynamic config (alias for M8) |
| `vR(flagName, default, ttl)` | Read a flag with time-based cache invalidation |
| `z6(error)` | Report an error |
| `k(message, {level})` | Debug log |
| `d1(level, event, data)` | Structured diagnostic log |
| `aT6(eventName, metadata)` | Log event to 1P pipeline |

---

## 2. Telemetry Dispatch

### The `d()` Function

```javascript
// Simplified from minified source
function d(eventName, metadata) {
  if (logger === null) {
    queue.push({ eventName, metadata, async: false });
    return;
  }
  logger.logEvent(eventName, metadata);
}
```

Events are queued in `Et6[]` until the logger (`Iw6`) is initialized. Once initialized, queued events are replayed via `queueMicrotask()`. The logger is a GrowthBook instance that forwards events to the 1P event pipeline.

### 1P Event Pipeline

The 1P (first-party) event system uses OpenTelemetry's `BatchLogRecordProcessor`:

1. Events are emitted via an OTel Logger (`com.anthropic.claude_code.events`)
2. Batched by `BatchLogRecordProcessor` (configurable via `tengu_1p_event_batch_config`)
3. Exported by a custom exporter to `https://api.anthropic.com/api/claude_code/metrics`
4. Failed events are persisted to disk as `1p_failed_events.{sessionId}.*.json` in the Statsig cache dir
5. Retries use exponential backoff with `maxAttempts` limit

### Event Envelope

Each event is wrapped with:
- `event_name` — the tengu_ prefixed name
- `event_id` — random UUID
- `core_metadata` — model, betas
- `user_metadata` — deviceId, sessionId, email, organizationUuid, accountUuid, platform, appVersion, subscriptionType, rateLimitTier
- `event_metadata` — event-specific payload

### Event Sampling

Some events are sampled via `tengu_1p_event_batch_config` dynamic config, which can specify per-event `sample_rate` (0.0-1.0).

---

## 3. Event Catalog

**614 unique telemetry events** found in the bundle. Grouped by category below.

### 3.1 Session Lifecycle (30 events)

| Event | Occurrences | Description |
|-------|-------------|-------------|
| `tengu_init` | 1 | Session initialization with full config snapshot |
| `tengu_started` | 1 | After setup complete |
| `tengu_startup_telemetry` | 1 | Git status, sandbox config, repo size |
| `tengu_startup_perf` | 1 | Performance profiling data |
| `tengu_exit` | 1 | Session end with cost/duration summary |
| `tengu_session_resumed` | 7 | Resume from saved session |
| `tengu_session_persistence_failed` | 2 | Transcript save failure |
| `tengu_session_memory_loaded` | 1 | Session memory hydrated |
| `tengu_session_memory_extraction` | 1 | Memory extracted from session |
| `tengu_session_memory_accessed` | 1 | Memory file accessed |
| `tengu_session_memory_file_read` | 1 | Memory file read |
| `tengu_session_file_read` | 1 | Session transcript read |
| `tengu_session_search_toggled` | 6 | Search within sessions toggled |
| `tengu_session_renamed` | 1 | Session rename completed |
| `tengu_session_rename_started` | 1 | Session rename initiated |
| `tengu_session_tagged` | 1 | Tag applied to session |
| `tengu_session_tag_filter_changed` | 1 | Tag filter changed |
| `tengu_session_preview_opened` | 1 | Session preview opened |
| `tengu_session_linked_to_pr` | 1 | Session linked to PR |
| `tengu_session_group_expanded` | 1 | Session group expanded |
| `tengu_session_forked_branches_fetched` | 1 | Forked branches fetched |
| `tengu_session_branch_filter_toggled` | 1 | Branch filter toggled |
| `tengu_session_all_projects_toggled` | 1 | All projects view toggled |
| `tengu_session_worktree_filter_toggled` | 1 | Worktree filter toggled |
| `tengu_concurrent_sessions` | 1 | Concurrent session detection |
| `tengu_concurrent_onquery_enqueued` | 1 | Concurrent query enqueued |
| `tengu_concurrent_onquery_detected` | 1 | Concurrent query detected |
| `tengu_continue` | 3 | Continue command issued |
| `tengu_continue_print` | 1 | Continue with print output |
| `tengu_cancel` | 4 | User cancellation |

### 3.2 API & Model (35 events)

| Event | Description |
|-------|-------------|
| `tengu_api_query` | API request sent (model, messageCount, tokens, provider, betas) |
| `tengu_api_success` | API response received (tokens, cost, duration, ttft, stop_reason) |
| `tengu_api_error` | API error (error type, status code, model) |
| `tengu_api_retry` | Request retry |
| `tengu_api_before_normalize` | Pre-normalization model name |
| `tengu_api_after_normalize` | Post-normalization model name |
| `tengu_api_cache_breakpoints` | Cache breakpoint info |
| `tengu_api_opus_fallback_triggered` | Opus fallback triggered |
| `tengu_api_custom_529_overloaded_error` | Custom overloaded error |
| `tengu_model_command_menu` | Model picker menu opened |
| `tengu_model_command_menu_effort` | Effort level changed in menu |
| `tengu_model_command_inline` | Inline model command |
| `tengu_model_command_inline_help` | Model command help shown |
| `tengu_model_picker_hotkey` | Model picker via hotkey |
| `tengu_model_fallback_triggered` | Model fallback |
| `tengu_model_whitespace_response` | Model returned whitespace |
| `tengu_startup_manual_model_config` | Manual model configuration |
| `tengu_streaming_error` | 8 | Streaming error |
| `tengu_streaming_fallback_to_non_streaming` | 3 | Fell back to non-streaming |
| `tengu_streaming_stall` | Streaming stall detected |
| `tengu_streaming_stall_summary` | Stall summary |
| `tengu_streaming_idle_timeout` | Streaming idle timeout |
| `tengu_streaming_tool_execution_used` | Streaming tool execution used |
| `tengu_streaming_tool_execution_not_used` | Streaming tool execution not used |
| `tengu_stream_no_events` | No streaming events received |
| `tengu_max_tokens_reached` | Max tokens limit hit |
| `tengu_max_tokens_context_overflow_adjustment` | Context overflow adjustment |
| `tengu_context_window_exceeded` | Context window exceeded |
| `tengu_context_size` | Context size measurement |
| `tengu_refusal_api_response` | Model refusal |
| `tengu_unknown_model_cost` | Unknown model cost lookup |
| `tengu_rate_limit_options_menu_select_upgrade` | Rate limit: upgrade selected |
| `tengu_rate_limit_options_menu_select_extra_usage` | Rate limit: extra usage selected |
| `tengu_rate_limit_options_menu_cancel` | Rate limit: menu cancelled |
| `tengu_sonnet45_to_46_migration` | Sonnet 4.5 to 4.6 migration |

### 3.3 Tool Use (40 events)

| Event | Description |
|-------|-------------|
| `tengu_tool_use_success` | Tool execution succeeded |
| `tengu_tool_use_error` | 4 | Tool execution error |
| `tengu_tool_use_cancelled` | 2 | Tool use cancelled |
| `tengu_tool_use_progress` | Tool progress update |
| `tengu_tool_use_show_permission_request` | Permission dialog shown |
| `tengu_tool_use_granted_in_config` | Granted by config rule |
| `tengu_tool_use_granted_by_permission_hook` | Granted by hook |
| `tengu_tool_use_granted_by_classifier` | Granted by auto-mode classifier |
| `tengu_tool_use_denied_in_config` | Denied by config rule |
| `tengu_tool_use_rejected_in_prompt` | Rejected by user |
| `tengu_tool_use_can_use_tool_rejected` | canUseTool returned false |
| `tengu_tool_use_can_use_tool_allowed` | canUseTool returned true |
| `tengu_tool_use_diff_computed` | 2 | Diff computed for file edit |
| `tengu_tool_use_tool_result_mismatch_error` | Tool result mismatch |
| `tengu_tool_empty_result` | Empty tool result |
| `tengu_tool_result_persisted` | Tool result persisted |
| `tengu_tool_result_persisted_message_budget` | Budget-limited tool result |
| `tengu_tool_result_pairing_repaired` | Repaired tool result pairing |
| `tengu_tool_input_alias_applied` | Input aliasing applied |
| `tengu_tool_search_outcome` | Tool search result |
| `tengu_tool_search_mode_decision` | Tool search mode decision |
| `tengu_unexpected_tool_result` | Unexpected tool result |
| `tengu_agent_tool_selected` | Agent tool selected |
| `tengu_agent_tool_completed` | Agent tool completed |
| `tengu_agent_tool_terminated` | 4 | Agent tool terminated |
| `tengu_deferred_tools_pool_change` | Deferred tools pool changed |
| `tengu_code_indexing_tool_used` | 2 | Code indexing tool used |

### 3.4 Bash & Security (50+ events)

| Event | Occurrences | Description |
|-------|-------------|-------------|
| `tengu_bash_security_check_triggered` | **42** | Security check triggered (highest frequency event) |
| `tengu_bash_tool_command_executed` | 1 | Bash command executed |
| `tengu_bash_tool_reset_to_original_dir` | 1 | CWD reset to original |
| `tengu_bash_tool_simple_echo` | 1 | Simple echo command detected |
| `tengu_bash_command_explicitly_backgrounded` | 1 | Command backgrounded |
| `tengu_bash_ast_too_complex` | 1 | AST too complex for analysis |
| `tengu_tree_sitter_security_divergence` | 2 | Tree-sitter vs regex divergence |

### 3.5 Auto Mode (12 events)

| Event | Description |
|-------|-------------|
| `tengu_auto_mode_outcome` | 12 | Auto-mode decision outcome |
| `tengu_auto_mode_decision` | 4 | Auto-mode classification decision |
| `tengu_auto_mode_opt_in_dialog_shown` | Dialog shown |
| `tengu_auto_mode_opt_in_dialog_accept` | Dialog accepted |
| `tengu_auto_mode_opt_in_dialog_accept_default` | Accepted default |
| `tengu_auto_mode_opt_in_dialog_decline` | 2 | Dialog declined |
| `tengu_auto_mode_malformed_tool_input` | Malformed tool input |
| `tengu_auto_mode_denial_limit_exceeded` | Denial limit exceeded |

### 3.6 OAuth & Authentication (35+ events)

| Event | Description |
|-------|-------------|
| `tengu_oauth_flow_start` | 2 | OAuth flow started |
| `tengu_oauth_success` | 4 | OAuth completed |
| `tengu_oauth_error` | 2 | OAuth error |
| `tengu_oauth_manual_entry` | 2 | Manual API key entry |
| `tengu_oauth_api_key` | 2 | API key auth |
| `tengu_oauth_automatic_redirect` | 2 | Auto redirect |
| `tengu_oauth_automatic_redirect_error` | 1 | Redirect error |
| `tengu_oauth_auth_code_received` | 1 | Auth code received |
| `tengu_oauth_token_exchange_success` | 1 | Token exchange success |
| `tengu_oauth_token_exchange_error` | 1 | Token exchange error |
| `tengu_oauth_token_refresh_success` | 1 | Token refresh success |
| `tengu_oauth_token_refresh_failure` | 1 | Token refresh failure |
| `tengu_oauth_token_refresh_starting` | 1 | Token refresh starting |
| `tengu_oauth_token_refresh_lock_acquiring` | 1 | Lock acquiring |
| `tengu_oauth_token_refresh_lock_acquired` | 1 | Lock acquired |
| `tengu_oauth_token_refresh_lock_releasing` | 1 | Lock releasing |
| `tengu_oauth_token_refresh_lock_released` | 1 | Lock released |
| `tengu_oauth_token_refresh_lock_error` | 1 | Lock error |
| `tengu_oauth_token_refresh_lock_retry` | 1 | Lock retry |
| `tengu_oauth_token_refresh_lock_retry_limit_reached` | 1 | Lock retry limit |
| `tengu_oauth_token_refresh_race_resolved` | 1 | Refresh race resolved |
| `tengu_oauth_token_refresh_race_recovered` | 1 | Refresh race recovered |
| `tengu_oauth_tokens_saved` | 1 | Tokens saved |
| `tengu_oauth_tokens_save_failed` | 1 | Token save failed |
| `tengu_oauth_tokens_save_exception` | 1 | Token save exception |
| `tengu_oauth_tokens_not_claude_ai` | 1 | Not Claude.ai token |
| `tengu_oauth_tokens_inference_only` | 1 | Inference-only token |
| `tengu_oauth_roles_stored` | 1 | OAuth roles stored |
| `tengu_oauth_profile_fetch_success` | 1 | Profile fetch success |
| `tengu_oauth_platform_selected` | 1 | Platform selected |
| `tengu_oauth_console_selected` | 1 | Console selected |
| `tengu_oauth_console_forced` | 1 | Console forced |
| `tengu_oauth_claudeai_selected` | 1 | Claude.ai selected |
| `tengu_oauth_claudeai_forced` | 1 | Claude.ai forced |
| `tengu_oauth_storage_warning` | 1 | Storage warning |
| `tengu_oauth_401_recovered_from_keychain` | 1 | 401 recovered from keychain |
| `tengu_login_from_refresh_token` | 1 | Login from refresh token |
| `tengu_api_key_saved_to_keychain` | 1 | Key saved to keychain |
| `tengu_api_key_saved_to_config` | 2 | Key saved to config |
| `tengu_api_key_keychain_error` | 1 | Keychain error |

### 3.7 MCP (Model Context Protocol) (30+ events)

| Event | Description |
|-------|-------------|
| `tengu_mcp_start` | MCP server started |
| `tengu_mcp_servers` | Server list snapshot |
| `tengu_mcp_list` | List command |
| `tengu_mcp_list_changed` | 5 | Server list changed |
| `tengu_mcp_add` | 3 | Server added |
| `tengu_mcp_delete` | 2 | Server deleted |
| `tengu_mcp_get` | Get server info |
| `tengu_mcp_server_connection_succeeded` | Connection success |
| `tengu_mcp_server_connection_failed` | Connection failed |
| `tengu_mcp_ide_server_connection_succeeded` | IDE server connected |
| `tengu_mcp_ide_server_connection_failed` | IDE server failed |
| `tengu_mcp_server_needs_auth` | 3 | Server needs auth |
| `tengu_mcp_session_expired` | Session expired |
| `tengu_mcp_elicitation_shown` | 2 | Elicitation shown |
| `tengu_mcp_elicitation_response` | 4 | Elicitation response |
| `tengu_mcp_dialog_choice` | Dialog choice |
| `tengu_mcp_multidialog_choice` | Multi-dialog choice |
| `tengu_mcp_tools_commands_loaded` | Tools loaded |
| `tengu_mcp_tool_call_auth_error` | Tool call auth error |
| `tengu_mcp_instructions_pool_change` | Instructions pool change |
| `tengu_mcp_reset_mcpjson_choices` | Reset JSON choices |
| `tengu_mcp_oauth_flow_start` | OAuth flow start |
| `tengu_mcp_oauth_flow_success` | OAuth flow success |
| `tengu_mcp_oauth_flow_error` | OAuth flow error |
| `tengu_mcp_auth_config_clear` | Auth config cleared |
| `tengu_mcp_auth_config_authenticate` | Auth config authenticate |
| `tengu_mcp_claudeai_proxy_401` | Claude.ai proxy 401 |
| `tengu_claudeai_mcp_eligibility` | 5 | Claude.ai MCP eligibility check |
| `tengu_claudeai_mcp_reconnect` | 2 | MCP reconnect |
| `tengu_claudeai_mcp_toggle` | MCP toggle |
| `tengu_claudeai_mcp_auth_started` | Auth started |
| `tengu_claudeai_mcp_auth_completed` | 2 | Auth completed |
| `tengu_claudeai_mcp_clear_auth_started` | Clear auth started |
| `tengu_claudeai_mcp_clear_auth_completed` | Clear auth completed |
| `tengu_at_mention_mcp_resource_error` | 5 | @mention MCP resource error |
| `tengu_at_mention_mcp_resource_success` | @mention MCP resource success |

### 3.8 Configuration & Settings (20+ events)

| Event | Description |
|-------|-------------|
| `tengu_config_changed` | 4 | Config setting changed |
| `tengu_config_parse_error` | Config file corrupted |
| `tengu_config_auth_loss_prevented` | 3 | Auth loss prevented |
| `tengu_config_stale_write` | Stale config write |
| `tengu_config_lock_contention` | Config lock contention |
| `tengu_config_cache_stats` | Config cache stats |
| `tengu_config_model_changed` | Model changed |
| `tengu_settings_sync_download_success` | Settings sync success |
| `tengu_settings_sync_download_skipped` | Settings sync skipped |
| `tengu_settings_sync_download_fetch_failed` | Settings sync fetch failed |
| `tengu_settings_sync_download_error` | Settings sync error |
| `tengu_settings_sync_download_empty` | Settings sync empty |
| `tengu_managed_settings_loaded` | Managed settings loaded |
| `tengu_managed_settings_security_dialog_shown` | Security dialog shown |
| `tengu_managed_settings_security_dialog_accepted` | Security dialog accepted |
| `tengu_managed_settings_security_dialog_rejected` | Security dialog rejected |

### 3.9 Plugins & Marketplace (25+ events)

| Event | Description |
|-------|-------------|
| `tengu_plugins_loaded` | Plugins loaded |
| `tengu_plugin_installed` | Plugin installed |
| `tengu_plugin_installed_cli` | Installed via CLI |
| `tengu_plugin_install_command` | Install command |
| `tengu_plugin_uninstalled_cli` | Uninstalled via CLI |
| `tengu_plugin_uninstall_command` | Uninstall command |
| `tengu_plugin_enabled_cli` | Enabled via CLI |
| `tengu_plugin_enable_command` | 2 | Enable command |
| `tengu_plugin_disabled_cli` | Disabled via CLI |
| `tengu_plugin_disabled_all_cli` | Disabled all via CLI |
| `tengu_plugin_disable_command` | 2 | Disable command |
| `tengu_plugin_update_command` | 2 | Update command |
| `tengu_plugin_updated_cli` | Updated via CLI |
| `tengu_plugin_list_command` | List command |
| `tengu_marketplace_added` | 2 | Marketplace plugin added |
| `tengu_marketplace_removed` | 2 | Marketplace plugin removed |
| `tengu_marketplace_updated` | 2 | Marketplace plugin updated |
| `tengu_marketplace_updated_all` | All plugins updated |
| `tengu_marketplace_background_install` | Background install |
| `tengu_official_marketplace_auto_install` | 6 | Official auto-install |
| `tengu_headless_plugin_install` | Headless install |
| `tengu_sync_plugin_install_timeout` | Sync install timeout |
| `tengu_dynamic_skills_changed` | 2 | Dynamic skills changed |
| `tengu_skill_loaded` | Skill loaded |
| `tengu_skill_file_changed` | Skill file changed |
| `tengu_skill_tool_invocation` | 2 | Skill tool invoked |
| `tengu_skill_tool_slash_prefix` | Slash prefix used |
| `tengu_skill_improvement_survey` | 2 | Improvement survey |

### 3.10 Compact / Context Management (15+ events)

| Event | Description |
|-------|-------------|
| `tengu_compact` | Compact triggered |
| `tengu_compact_failed` | 4 | Compact failed |
| `tengu_compact_streaming_retry` | Streaming retry during compact |
| `tengu_compact_cache_sharing_success` | Cache sharing success |
| `tengu_compact_cache_sharing_fallback` | 2 | Cache sharing fallback |
| `tengu_partial_compact` | Partial compact |
| `tengu_partial_compact_failed` | 3 | Partial compact failed |
| `tengu_auto_compact_succeeded` | Auto-compact success |
| `tengu_auto_compact_setting_changed` | Auto-compact setting changed |
| `tengu_post_autocompact_turn` | Post auto-compact turn |
| `tengu_post_compact_survey_event` | 2 | Post-compact survey |
| `tengu_sm_compact_threshold_exceeded` | Session memory compact threshold |
| `tengu_sm_compact_summarized_id_not_found` | Summarized ID not found |
| `tengu_sm_compact_resumed_session` | Compact on resumed session |
| `tengu_sm_compact_no_session_memory` | No session memory |
| `tengu_sm_compact_error` | Session memory compact error |
| `tengu_sm_compact_empty_template` | Empty template |

### 3.11 Worktree (6 events)

| Event | Description |
|-------|-------------|
| `tengu_worktree_created` | 2 | Worktree created |
| `tengu_worktree_removed` | 2 | Worktree removed |
| `tengu_worktree_kept` | 3 | Worktree kept |
| `tengu_worktree_detection` | 2 | Worktree detected |

### 3.12 Teleport (15 events)

| Event | Description |
|-------|-------------|
| `tengu_teleport_started` | Teleport started |
| `tengu_teleport_print` | Teleport output printed |
| `tengu_teleport_interactive_mode` | Interactive mode |
| `tengu_teleport_first_message_success` | First message success |
| `tengu_teleport_first_message_error` | First message error |
| `tengu_teleport_resume_session` | 2 | Resume session |
| `tengu_teleport_resume_error` | 3 | Resume error |
| `tengu_teleport_errors_resolved` | Errors resolved |
| `tengu_teleport_errors_detected` | Errors detected |
| `tengu_teleport_cancelled` | Cancelled |
| `tengu_teleport_error_session_not_found_404` | Session not found |
| `tengu_teleport_error_repo_not_in_git_dir_sessions_api` | Not in git dir |
| `tengu_teleport_error_repo_mismatch_sessions_api` | Repo mismatch |
| `tengu_teleport_error_git_not_clean` | Git not clean |
| `tengu_teleport_error_branch_checkout_failed` | Branch checkout failed |

### 3.13 Bridge / CCR (30+ events)

Events prefixed with `tengu_bridge_` handle the bridge mode (remote session control):

| Event | Description |
|-------|-------------|
| `tengu_bridge_started` | Bridge started |
| `tengu_bridge_shutdown` | Bridge shutdown |
| `tengu_bridge_command` | 3 | Bridge command |
| `tengu_bridge_message_received` | 2 | Message received |
| `tengu_bridge_poll_give_up` | 2 | Poll give up |
| `tengu_bridge_heartbeat_mode_entered` | 2 | Heartbeat mode |
| `tengu_bridge_heartbeat_mode_exited` | 2 | Heartbeat mode exited |
| `tengu_bridge_heartbeat_error` | 2 | Heartbeat error |
| `tengu_bridge_reconnected` | Reconnected |
| `tengu_bridge_registration_failed` | Registration failed |
| `tengu_bridge_fatal_error` | Fatal error |
| `tengu_bridge_token_refreshed` | Token refreshed |
| `tengu_bridge_work_secret_failed` | Work secret failed |
| `tengu_bridge_session_started` | Session started |
| `tengu_bridge_session_done` | Session done |
| `tengu_bridge_session_timeout` | Session timeout |
| `tengu_bridge_repl_*` | 15+ REPL-specific bridge events |

### 3.14 UI & Input (35+ events)

| Event | Description |
|-------|-------------|
| `tengu_input_prompt` | 2 | User prompt submitted |
| `tengu_input_command` | 2 | Command entered |
| `tengu_input_slash_invalid` | 2 | Invalid slash command |
| `tengu_input_slash_missing` | Missing slash command |
| `tengu_input_bash` | Bash input |
| `tengu_copy` | 4 | Copy action |
| `tengu_paste_text` | Text pasted |
| `tengu_paste_image` | Image pasted |
| `tengu_pasted_image_resize_attempt` | Image resize attempt |
| `tengu_voice_toggled` | 2 | Voice toggled |
| `tengu_voice_recording_started` | Voice recording started |
| `tengu_voice_recording_completed` | Voice recording completed |
| `tengu_voice_stream_early_retry` | Voice stream retry |
| `tengu_brief_mode_toggled` | 4 | Brief mode toggled |
| `tengu_brief_send` | Brief response sent |
| `tengu_fast_mode_toggled` | 2 | Fast mode toggled |
| `tengu_fast_mode_picker_shown` | Fast mode picker shown |
| `tengu_fast_mode_overage_rejected` | Overage rejected |
| `tengu_fast_mode_fallback_triggered` | Fallback triggered |
| `tengu_thinking_toggled` | Thinking toggled |
| `tengu_thinking_toggled_hotkey` | Via hotkey |
| `tengu_mode_cycle` | 2 | Mode cycle |
| `tengu_editor_mode_changed` | 2 | Editor mode changed |
| `tengu_external_editor_used` | External editor used |
| `tengu_external_editor_hint_shown` | Editor hint shown |
| `tengu_help_toggled` | Help toggled |
| `tengu_tip_shown` | Tip shown |
| `tengu_tips_setting_changed` | Tips setting changed |
| `tengu_status_line_mount` | Status line mounted |
| `tengu_flicker` | UI flicker detected |
| `tengu_keybinding_fallback_used` | 2 | Keybinding fallback |
| `tengu_custom_keybindings_loaded` | Custom keybindings |

### 3.15 File Operations (25+ events)

| Event | Description |
|-------|-------------|
| `tengu_file_operation` | File operation |
| `tengu_file_changed` | File changed |
| `tengu_file_read_limits_override` | Read limits overridden |
| `tengu_file_suggestions_ripgrep` | File suggestions via rg |
| `tengu_file_suggestions_query` | File suggestions query |
| `tengu_file_suggestions_git_ls_files` | File suggestions via git |
| `tengu_file_history_snapshot_success` | Snapshot created |
| `tengu_file_history_snapshot_failed` | Snapshot failed |
| `tengu_file_history_track_edit_success` | Edit tracked |
| `tengu_file_history_track_edit_failed` | 3 | Edit tracking failed |
| `tengu_file_history_rewind_success` | Rewind success |
| `tengu_file_history_rewind_failed` | 2 | Rewind failed |
| `tengu_file_history_rewind_restore_file_failed` | 3 | Restore failed |
| `tengu_file_history_resume_copy_failed` | Resume copy failed |
| `tengu_file_history_backup_file_created` | Backup created |
| `tengu_file_history_backup_file_failed` | Backup failed |
| `tengu_file_history_backup_deleted_file` | Deleted file backed up |
| `tengu_file_history_snapshots_setting_changed` | Snapshots setting changed |
| `tengu_pdf_page_extraction` | 3 | PDF page extraction |
| `tengu_pdf_reference_attachment` | PDF reference attached |
| `tengu_repo_text_file_size` | 2 | Repo text file size |
| `tengu_watched_file_compression_failed` | File compression failed |

### 3.16 Git Operations (5 events)

| Event | Description |
|-------|-------------|
| `tengu_git_operation` | 5 | Git operation performed |
| `tengu_git_index_lock_error` | Index lock error |

### 3.17 Permissions (10+ events)

| Event | Description |
|-------|-------------|
| `tengu_permission_request_escape` | 2 | Permission request escaped |
| `tengu_permission_request_option_selected` | Option selected |
| `tengu_permission_explainer_generated` | Explainer generated |
| `tengu_permission_explainer_shortcut_used` | Shortcut used |
| `tengu_permission_explainer_error` | 2 | Explainer error |
| `tengu_bypass_permissions_mode_dialog_shown` | Dialog shown |
| `tengu_bypass_permissions_mode_dialog_accept` | Dialog accepted |
| `tengu_trust_dialog_shown` | Trust dialog shown |
| `tengu_trust_dialog_accept` | Trust dialog accepted |

### 3.18 Hooks (10+ events)

| Event | Description |
|-------|-------------|
| `tengu_run_hook` | 2 | Hook executed |
| `tengu_hooks_command` | Hooks command |
| `tengu_hook_created` | Hook created |
| `tengu_hook_deleted` | Hook deleted |
| `tengu_pre_tool_hooks_cancelled` | Pre-tool hooks cancelled |
| `tengu_pre_tool_hook_error` | Pre-tool hook error |
| `tengu_post_tool_hooks_cancelled` | Post-tool hooks cancelled |
| `tengu_post_tool_hook_error` | Post-tool hook error |
| `tengu_post_tool_failure_hooks_cancelled` | Failure hooks cancelled |
| `tengu_post_tool_failure_hook_error` | Failure hook error |
| `tengu_pre_stop_hooks_cancelled` | Pre-stop hooks cancelled |
| `tengu_stop_hook_error` | Stop hook error |
| `tengu_agent_stop_hook_error` | 2 | Agent stop hook error |
| `tengu_agent_stop_hook_success` | Agent stop hook success |
| `tengu_agent_stop_hook_max_turns` | Max turns reached |
| `tengu_repl_hook_finished` | REPL hook finished |

### 3.19 Update System (20+ events)

| Event | Description |
|-------|-------------|
| `tengu_update_check` | Update check |
| `tengu_version_check_success` | Version check success |
| `tengu_version_check_failure` | Version check failure |
| `tengu_version_lock_acquired` | 4 | Version lock acquired |
| `tengu_version_lock_failed` | 4 | Version lock failed |
| `tengu_autoupdate_enabled` | Auto-update enabled |
| `tengu_autoupdate_channel_changed` | 2 | Channel changed |
| `tengu_auto_updater_success` | Auto-updater success |
| `tengu_auto_updater_fail` | Auto-updater failure |
| `tengu_auto_updater_lock_contention` | Lock contention |
| `tengu_auto_updater_windows_npm_in_wsl` | Windows npm in WSL |
| `tengu_native_auto_updater_start` | Native updater start |
| `tengu_native_auto_updater_success` | Native updater success |
| `tengu_native_auto_updater_fail` | Native updater fail |
| `tengu_native_auto_updater_up_to_date` | Already up to date |
| `tengu_native_auto_updater_lock_contention` | Lock contention |
| `tengu_native_update_complete` | 2 | Native update complete |
| `tengu_native_update_skipped_minimum_version` | Skipped: minimum version |
| `tengu_native_update_skipped_max_version` | Skipped: max version |
| `tengu_native_update_lock_failed` | Lock failed |
| `tengu_native_install_binary_success` | Binary install success |
| `tengu_native_install_binary_failure` | 2 | Binary install failure |
| `tengu_native_install_package_success` | Package install success |
| `tengu_native_install_package_failure` | 3 | Package install failure |
| `tengu_native_version_cleanup` | 2 | Version cleanup |
| `tengu_native_temp_files_cleanup` | Temp files cleanup |
| `tengu_native_stale_locks_cleanup` | Stale locks cleanup |
| `tengu_native_staging_cleanup` | Staging cleanup |

### 3.20 Team Memory (10+ events)

| Event | Description |
|-------|-------------|
| `tengu_team_mem_sync_started` | Sync started |
| `tengu_team_mem_sync_pull` | 6 | Pull sync |
| `tengu_team_mem_sync_push` | 8 | Push sync |
| `tengu_team_mem_accessed` | Team memory accessed |
| `tengu_team_mem_file_read` | File read |
| `tengu_team_mem_file_write` | File write |
| `tengu_team_mem_file_edit` | File edit |
| `tengu_team_mem_secret_skipped` | Secret skipped |
| `tengu_team_memdir_disabled` | Team memdir disabled |
| `tengu_team_created` | Team created |
| `tengu_team_deleted` | Team deleted |
| `tengu_teammate_mode_changed` | Teammate mode changed |

### 3.21 CLAUDE.md & Memory (15+ events)

| Event | Description |
|-------|-------------|
| `tengu_claudemd__initial_load` | CLAUDE.md initial load |
| `tengu_write_claudemd` | 2 | CLAUDE.md written |
| `tengu_claude_md_permission_error` | Permission error |
| `tengu_claude_rules_md_permission_error` | Rules permission error |
| `tengu_claude_md_includes_dialog_shown` | Includes dialog shown |
| `tengu_claude_md_external_includes_dialog_accepted` | External includes accepted |
| `tengu_claude_md_external_includes_dialog_declined` | External includes declined |
| `tengu_memdir_loaded` | 2 | Memory dir loaded |
| `tengu_memdir_accessed` | Memory dir accessed |
| `tengu_memdir_file_read` | Memory file read |
| `tengu_memdir_file_write` | Memory file write |
| `tengu_memdir_file_edit` | Memory file edit |
| `tengu_memdir_disabled` | Memory dir disabled |
| `tengu_agent_memory_loaded` | 4 | Agent memory loaded |
| `tengu_auto_memory_toggled` | Auto memory toggled |

### 3.22 Error Events (10+ events)

| Event | Description |
|-------|-------------|
| `tengu_uncaught_exception` | Uncaught exception |
| `tengu_unhandled_rejection` | Unhandled promise rejection |
| `tengu_query_error` | Query error |
| `tengu_shell_unknown_error` | Shell unknown error |
| `tengu_shell_snapshot_failed` | Shell snapshot failed |
| `tengu_shell_snapshot_error` | Shell snapshot error |
| `tengu_shell_completion_failed` | Shell completion failed |
| `tengu_atomic_write_error` | Atomic write error |
| `tengu_structured_output_failure` | Structured output failure |
| `tengu_node_warning` | Node.js warning |

### 3.23 Miscellaneous (30+ events)

| Event | Description |
|-------|-------------|
| `tengu_onboarding_step` | Onboarding step |
| `tengu_began_setup` | Setup began |
| `tengu_setup_token_command` | Token setup command |
| `tengu_setup_github_actions_started` | GitHub Actions setup started |
| `tengu_setup_github_actions_completed` | Setup completed |
| `tengu_setup_github_actions_failed` | 8 | Setup failed |
| `tengu_install_github_app_started` | GitHub App install started |
| `tengu_install_github_app_completed` | Install completed |
| `tengu_install_github_app_step_completed` | 13 | Step completed |
| `tengu_install_github_app_error` | 3 | Install error |
| `tengu_install_slack_app_clicked` | Slack app install clicked |
| `tengu_prompt_suggestion_init` | 6 | Prompt suggestion init |
| `tengu_prompt_suggestion` | 3 | Prompt suggestion shown |
| `tengu_feedback_survey_event` | 6 | Feedback survey |
| `tengu_bug_report_submitted` | Bug report submitted |
| `tengu_doctor_command` | Doctor command |
| `tengu_single_word_prompt` | Single word prompt |
| `tengu_code_prompt_ignored` | Code prompt ignored |
| `tengu_conversation_rewind` | Conversation rewind |
| `tengu_conversation_forked` | Conversation forked |
| `tengu_fork_agent_query` | Fork agent query |
| `tengu_cost_threshold_reached` | Cost threshold reached |
| `tengu_cost_threshold_acknowledged` | Threshold acknowledged |
| `tengu_timer` | Timer metric |
| `tengu_heap_dump` | 2 | Heap dump |
| `tengu_ultrathink` | Ultra-think mode |
| `tengu_speculation` | Speculative execution |
| `tengu_unary_event` | Unary event |
| `tengu_notification_method_used` | Notification method used |
| `tengu_scheduled_task_fire` | Scheduled task fired |
| `tengu_scheduled_task_missed` | Scheduled task missed |
| `tengu_scheduled_task_expired` | Scheduled task expired |
| `tengu_remote_create_session` | Remote session creation |
| `tengu_remote_create_session_success` | Remote session success |
| `tengu_remote_create_session_error` | Remote session error |
| `tengu_desktop_upsell_shown` | Desktop upsell shown |
| `tengu_switch_to_subscription_notice_shown` | Subscription notice shown |
| `tengu_guest_passes_visited` | Guest passes visited |
| `tengu_guest_passes_upsell_shown` | Upsell shown |
| `tengu_guest_passes_link_copied` | Link copied |

### 3.24 System Prompt (5 events)

| Event | Description |
|-------|-------------|
| `tengu_sysprompt_block` | System prompt block |
| `tengu_sysprompt_boundary_found` | Boundary marker found |
| `tengu_sysprompt_missing_boundary_marker` | Missing boundary |
| `tengu_sysprompt_using_tool_based_cache` | Tool-based cache used |

### 3.25 Plan Mode (5 events)

| Event | Description |
|-------|-------------|
| `tengu_plan_enter` | Plan mode entered |
| `tengu_plan_exit` | 9 | Plan mode exited |
| `tengu_plan_external_editor_used` | External editor in plan mode |

### 3.26 Transcript & Message (15+ events)

| Event | Description |
|-------|-------------|
| `tengu_transcript_accessed` | Transcript accessed |
| `tengu_transcript_view_enter` | View entered |
| `tengu_transcript_view_exit` | View exited |
| `tengu_transcript_exit` | Transcript exit |
| `tengu_transcript_toggle_show_all` | Toggle show all |
| `tengu_transcript_parent_cycle` | Parent cycle |
| `tengu_transcript_input_to_teammate` | Input to teammate |
| `tengu_message_selector_opened` | Message selector opened |
| `tengu_message_selector_selected` | Selected |
| `tengu_message_selector_cancelled` | Cancelled |
| `tengu_message_selector_restore_option_selected` | Restore selected |
| `tengu_message_level_tool_result_budget_enforced` | Budget enforced |
| `tengu_orphaned_messages_tombstoned` | Orphaned messages cleaned |
| `tengu_filtered_whitespace_only_assistant` | Whitespace filtered |
| `tengu_filtered_trailing_thinking_block` | Trailing thinking filtered |
| `tengu_filtered_orphaned_thinking_message` | Orphaned thinking filtered |
| `tengu_fixed_empty_assistant_content` | Empty content fixed |

### 3.27 Accept/Reject Feedback (6 events)

| Event | Description |
|-------|-------------|
| `tengu_accept_submitted` | 3 | Accept submitted |
| `tengu_accept_feedback_mode_entered` | 3 | Accept feedback entered |
| `tengu_accept_feedback_mode_collapsed` | 3 | Accept feedback collapsed |
| `tengu_reject_submitted` | 3 | Reject submitted |
| `tengu_reject_feedback_mode_entered` | 3 | Reject feedback entered |
| `tengu_reject_feedback_mode_collapsed` | 3 | Reject feedback collapsed |

### 3.28 IDE Extension (8 events)

| Event | Description |
|-------|-------------|
| `tengu_ext_installed` | Extension installed |
| `tengu_ext_install_error` | Install error |
| `tengu_ext_will_show_diff` | Will show diff |
| `tengu_ext_diff_accepted` | Diff accepted |
| `tengu_ext_diff_rejected` | Diff rejected |
| `tengu_ext_at_mentioned` | @mentioned |
| `tengu_ext_ide_command` | IDE command |

### 3.29 Claude in Chrome (5 events)

| Event | Description |
|-------|-------------|
| `tengu_claude_in_chrome_setup` | Chrome setup |
| `tengu_claude_in_chrome_setup_failed` | Setup failed |
| `tengu_claude_in_chrome_setting_changed` | Setting changed |
| `tengu_claude_in_chrome_onboarding_shown` | Onboarding shown |

### 3.30 Grove / Privacy Policy (8 events)

| Event | Description |
|-------|-------------|
| `tengu_grove_policy_viewed` | Policy viewed |
| `tengu_grove_policy_toggled` | Policy toggled |
| `tengu_grove_policy_submitted` | 2 | Policy submitted |
| `tengu_grove_policy_exited` | Policy exited |
| `tengu_grove_policy_escaped` | Policy escaped |
| `tengu_grove_policy_dismissed` | Policy dismissed |
| `tengu_grove_print_viewed` | Print viewed |
| `tengu_grove_privacy_settings_viewed` | Privacy settings viewed |
| `tengu_grove_oauth_401_received` | OAuth 401 received |

---

## 4. GrowthBook Feature Flags

**77 unique feature flags** found via `M8("tengu_*")` calls. Plus 2 additional async flags via `tE1()`.

### 4.1 Named/Descriptive Flags

These flags have self-explanatory names:

| Flag | Default | Description |
|------|---------|-------------|
| `tengu_attribution_header` | - | Attribution header for API requests |
| `tengu_auto_background_agents` | - | Auto background agents |
| `tengu_auto_mode_config` | - | Auto mode configuration |
| `tengu_ccr_bridge` | - | CCR bridge mode (also tE1 async) |
| `tengu_chrome_auto_enable` | - | Chrome extension auto-enable |
| `tengu_compact_cache_prefix` | - | Compact cache prefix |
| `tengu_compact_streaming_retry` | - | Retry compact on streaming error |
| `tengu_destructive_command_warning` | - | Warning for destructive commands |
| `tengu_disable_streaming_to_non_streaming_fallback` | - | Disable streaming fallback |
| `tengu_immediate_model_command` | - | Immediate model command |
| `tengu_keybinding_customization_release` | - | Keybinding customization |
| `tengu_mcp_elicitation` | - | MCP elicitation support |
| `tengu_permission_explainer` | - | Permission explainer feature |
| `tengu_pid_based_version_locking` | - | PID-based version locking |
| `tengu_plan_mode_interview_phase` | - | Plan mode interview phase |
| `tengu_pr_status_cli` | - | PR status in CLI |
| `tengu_prompt_cache_1h_config` | - | 1-hour prompt cache config |
| `tengu_remote_backend` | - | Remote backend |
| `tengu_session_memory` | - | Session memory feature |
| `tengu_sm_compact` | - | Session memory compact |
| `tengu_streaming_text` | - | Streaming text display |
| `tengu_system_prompt_global_cache` | - | System prompt global cache |
| `tengu_tool_input_aliasing` | - | Tool input aliasing |
| `tengu_tool_search_unsupported_models` | - | Tool search for unsupported models |
| `tengu_penguins_off` | - | Fast mode ("penguins") off switch |
| `tengu_fgts` | - | Fine-grained tool streaming |

### 4.2 Codename Flags (A/B Experiments)

These flags use opaque codenames, likely for A/B experiments:

| Flag | Notes |
|------|-------|
| `tengu_amber_flint` | - |
| `tengu_amber_prism` | - |
| `tengu_amber_quartz` | - |
| `tengu_amber_wren` | - |
| `tengu_basalt_3kr` | - |
| `tengu_bergotte_lantern` | - |
| `tengu_chomp_inflection` | Gates prompt suggestion feature (default true) |
| `tengu_cicada_nap_ms` | Likely a timeout/delay value |
| `tengu_cobalt_compass` | - |
| `tengu_cobalt_frost` | - |
| `tengu_collage_kaleidoscope` | - |
| `tengu_copper_bridge` | - |
| `tengu_copper_wren` | - |
| `tengu_coral_fern` | - |
| `tengu_cork_m4q` | - |
| `tengu_defer_all_bn4` | - |
| `tengu_glacier_2xr` | - |
| `tengu_granite_whisper` | - |
| `tengu_grey_step2` | - |
| `tengu_grey_wool` | - |
| `tengu_hawthorn_steeple` | - |
| `tengu_hawthorn_window` | - |
| `tengu_herring_clock` | - |
| `tengu_kairos_brief` | Brief mode experiment |
| `tengu_kairos_brief_config` | Brief mode config |
| `tengu_lean_cast` | - |
| `tengu_marble_anvil` | - |
| `tengu_marble_sandcastle` | - |
| `tengu_marble_whisper2` | - |
| `tengu_miraculo_the_bard` | - |
| `tengu_miraculo_the_bard2` | - |
| `tengu_moth_copse` | - |
| `tengu_orchid_trellis` | - |
| `tengu_paper_halyard` | - |
| `tengu_pebble_leaf_prune` | - |
| `tengu_pewter_gull` | - |
| `tengu_pewter_ledger` | - |
| `tengu_plum_vx3` | - |
| `tengu_quartz_lantern` | - |
| `tengu_quiet_fern` | - |
| `tengu_quiet_hollow` | - |
| `tengu_scarf_coffee` | - |
| `tengu_slate_ridge` | - |
| `tengu_sotto_voce` | - |
| `tengu_swinburne_dune` | - |
| `tengu_tangerine_ladder_boost` | - |
| `tengu_tight_weave` | - |
| `tengu_trace_lantern` | - |
| `tengu_tst_hint_m7r` | Tool search hint |
| `tengu_tst_kx7` | Tool search experiment (boolean, default false) |
| `tengu_turtle_carbon` | - |

### 4.3 Async Feature Flags (tE1)

| Flag | Description |
|------|-------------|
| `tengu_ccr_bridge` | CCR bridge mode |
| `tengu_ccr_bridge_multi_session` | CCR bridge multi-session |

### 4.4 Additional Non-tengu Flags

| Flag | Description |
|------|-------------|
| `enhanced_telemetry_beta` | Enhanced OTel telemetry (default false) |

---

## 5. Dynamic Configs

4 dynamic configs fetched via `JE()`:

| Config Name | Description | Default Value |
|-------------|-------------|---------------|
| `tengu_1p_event_batch_config` | Event batching params: `scheduledDelayMillis`, `maxExportBatchSize`, `maxQueueSize` | `{scheduledDelayMillis: 5000, maxExportBatchSize: 200, maxQueueSize: 8192}` |
| `tengu_bridge_min_version` | Minimum bridge version: `minVersion` | `{minVersion: "1.0.88"}` |
| `tengu_desktop_upsell` | Desktop upsell config: `show` | `{show: false}` |
| `tengu_sm_config` | Session memory config: `minimumMessageTokensToInit`, `minimumTokensBetweenUpdate`, `toolCallsBetweenUpdates` | `{minimumMessageTokensToInit: 140000, minimumTokensBetweenUpdate: 10000, toolCallsBetweenUpdates: 5}` |

Additional configs found in the Statsig cache (not directly referenced by name):
- `tengu_frond_boric` — Per-feature kill switch (1P events, etc.)
- Spinner "thinking" words list (200+ words like "Clauding", "Cogitating", etc.)
- Feedback survey config (timing, probability, model list)
- Help documentation subpages list
- Auto-compact config (`enabled`, `tokenThreshold`)
- Capable model config (`capableModel: "dodo-v5-prod"`)
- UI tip configs (`hide_terminal_tip`, `hide_claudemd_tip`, `hide_questions_changes_tips`)

---

## 6. Statsig Cache

Located at `~/.claude/statsig/`, containing:

| File | Purpose |
|------|---------|
| `statsig.stable_id.{hash}` | Persistent device ID (UUID, survives restarts) |
| `statsig.session_id.{hash}` | Current session ID with timestamps |
| `statsig.last_modified_time.evaluations` | Cache freshness timestamp |
| `statsig.cached.evaluations.{hash}` | Full feature flag + dynamic config evaluations |

### Cached Evaluations Structure

```json
{
  "source": "NetworkNotModified",
  "data": "{\"feature_gates\": {...}, \"dynamic_configs\": {...}}",
  "receivedAt": 1773425876650,
  "stableID": "a0080705-...",
  "fullUserHash": "859515449"
}
```

The `data` field contains:
- `feature_gates` — Hashed gate IDs (DJB2 hash) with boolean values and rule IDs
- `dynamic_configs` — Hashed config IDs with JSON values
- `evaluated_keys` — The user attributes used for evaluation (hashed userID, stableID, organizationUUID, sessionId)
- `derived_fields` — Server-derived fields: `ip`, `country`, `appVersion`, `browserName`, `osName`
- `target_app_used` — `"Claude Code - Everyone Can See These Names"`

### Offline Behavior

1. On startup, GrowthBook client checks cached evaluations first
2. Attempts network fetch with 5-second timeout
3. If network fails, falls back to cached values
4. `$S1` flag tracks whether trust (auth) is established — if not, remote eval is skipped
5. Cache TTL: 6 hours (`Nzz = 21600000ms`)

---

## 7. Error Reporting

### z6() Function

```javascript
function z6(error) {
  // Disabled for Bedrock/Vertex/Foundry, DISABLE_ERROR_REPORTING, DISABLE_NONESSENTIAL_TRAFFIC
  if (bedrock || vertex || foundry || DISABLE_ERROR_REPORTING || DISABLE_NONESSENTIAL_TRAFFIC)
    return;

  // Log to rolling error buffer (max ~100 entries)
  errorBuffer.push({ error: stack, timestamp: ISO });

  // Forward to NS logger (OTel pipeline)
  NS.logError(error);
}
```

**No Sentry or Bugsnag.** Errors are sent through the same OTel pipeline to `https://api.anthropic.com/api/claude_code/metrics`. The `reportError` in the bundle is Node.js's built-in `reportError`.

Errors are also:
- Stored in a rolling buffer (`J81[]`, ~100 entries)
- Available via `_$6()` for including in result events
- Logged to debug file if debug logging is enabled

---

## 8. Debug Logging

### k() Function

```javascript
function k(message, { level } = { level: "debug" }) {
  if (levelMap[level] < levelMap[currentLevel()]) return;
  // Write to debug log file
}
```

### Configuration

| Env Var | Purpose |
|---------|---------|
| `CLAUDE_CODE_DEBUG_LOGS_DIR` | Override debug log directory (default: `~/.claude/debug/`) |
| `CLAUDE_CODE_DEBUG_LOG_LEVEL` | Set log level: `debug`, `info`, `warn`, `error` |
| `CLAUDE_CODE_DIAGNOSTICS_FILE` | Enable structured `d1()` diagnostic logging to file |

### Debug Directory

`~/.claude/debug/` contains:
- `{session-uuid}.txt` — Per-session debug logs
- `latest` — Symlink to most recent session log

### Structured Diagnostics (d1)

Only active when `CLAUDE_CODE_DIAGNOSTICS_FILE` is set. Writes JSON lines:
```json
{"timestamp":"...","level":"info","event":"settings_load_completed","data":{"duration_ms":5,"source_count":3}}
```

---

## 9. Usage / Cost Tracking

### Cost Calculation

The `v1` object (global usage tracker) maintains:
- `totalCostUSD` — Running total cost
- `totalAPIDuration` — Total API time (ms)
- `totalAPIDurationWithoutRetries` — Excluding retries
- `totalToolDuration` — Total tool execution time
- `tokenSaverBytesSaved` / `tokenSaverHits` — Token saver stats
- Per-turn metrics: `turnToolDurationMs`, `turnToolCount`, `turnHookDurationMs`

### Cost is tracked per API call

The `tengu_api_success` event includes:
- `inputTokens`, `outputTokens`
- `cachedInputTokens`, `uncachedInputTokens`
- `costUSD` — Per-request cost
- `durationMs`, `ttftMs` (time to first token)

### Session Summary

The `tengu_exit` event includes aggregate metrics:
- `last_session_cost`
- `last_session_api_duration`
- `last_session_tool_duration`
- `last_session_duration`
- `last_session_lines_added`, `last_session_lines_removed`
- `last_session_total_input_tokens`

### API Endpoint for Metrics

Two metrics endpoints:
1. `https://api.anthropic.com/api/claude_code/metrics` — Event/log ingestion (OTel)
2. `https://api.anthropic.com/api/claude_code/organizations/metrics_enabled` — Check if org metrics are enabled

---

## 10. Update Checking

### Auto-Update System

1. **Channel**: `autoUpdatesChannel` setting — `"latest"` (default) or `"stable"`
2. **Check**: Fetches latest version from NPM or native binary manifest
3. **Lock**: Uses file-based locking (`tengu_version_lock_acquired/failed`) to prevent concurrent updates
4. **Install**: For native installs, downloads binary; for npm, runs npm update
5. **Minimum version**: `minimumVersion` setting prevents downgrades
6. **Max version**: `tengu_bridge_min_version` config caps updates

### Disable Auto-Updates

- `DISABLE_AUTOUPDATER` env var
- `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` env var
- `autoUpdates: false` in settings (unless `autoUpdatesProtectedForNative`)

### Update Telemetry Events

Full lifecycle: `tengu_update_check` -> `tengu_auto_updater_*` / `tengu_native_auto_updater_*` -> `tengu_native_update_complete`

### Changelog

Fetched from `https://raw.githubusercontent.com/anthropics/claude-code/refs/heads/main/CHANGELOG.md` and cached locally.

---

## 11. Privacy & Opt-Out

### What Data is Collected

1. **Device ID** — Persistent UUID stored in Statsig cache (`stableID`)
2. **Session ID** — Per-session UUID
3. **Account/Org UUID** — If authenticated via OAuth
4. **Email** — If authenticated via OAuth
5. **Platform** — OS/architecture
6. **App version** — Claude Code version
7. **Subscription type** — Free/Pro/Team/Enterprise
8. **IP address** — Derived server-side (visible in Statsig cache as `derived_fields.ip`)
9. **Country** — Derived from IP
10. **API usage** — Token counts, costs, models used, durations
11. **Feature interactions** — Tool usage, commands, settings changes
12. **Error stack traces** — Via `z6()`

### Opt-Out Mechanisms

| Mechanism | What it Disables |
|-----------|-----------------|
| `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` | **Master kill switch**: disables telemetry, auto-updates, feature flags, feedback, bug reports, changelog fetch, guest passes, metrics |
| `DISABLE_TELEMETRY` | Disables the `fW()` telemetry check (affects 1P logging) |
| `DISABLE_ERROR_REPORTING` | Disables `z6()` error reporting |
| `DISABLE_AUTOUPDATER` | Disables auto-updates only |
| `DISABLE_FEEDBACK_COMMAND` | Disables feedback command |
| `DISABLE_BUG_COMMAND` | Disables bug report command |
| `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY` | Disables in-session surveys |
| Bedrock/Vertex/Foundry mode | Automatically disables all telemetry and error reporting |

### OTel Telemetry (Enhanced)

Additional opt-in telemetry via OpenTelemetry:
- `CLAUDE_CODE_ENABLE_TELEMETRY` — Enables OTel trace/metric export
- `CLAUDE_CODE_ENHANCED_TELEMETRY_BETA` / `ENABLE_ENHANCED_TELEMETRY_BETA` — Enhanced beta telemetry
- Supports OTLP export (gRPC, HTTP/JSON, HTTP/protobuf) via standard `OTEL_*` env vars
- Enterprise/Team accounts may have it auto-enabled

### GrowthBook Attributes Sent

When authenticated, the following attributes are sent to GrowthBook for feature evaluation:
- `id` (device ID)
- `sessionId`
- `deviceID`
- `platform`
- `organizationUUID`
- `accountUUID`
- `userType`
- `subscriptionType`
- `rateLimitTier`
- `firstTokenTime`
- `email`
- `appVersion`
- `githubActionsMetadata`

---

## Appendix: Architecture Diagram

```
User Action
    |
    v
d("tengu_*", payload)    ──>  Et6[] queue (if logger not ready)
    |                              |
    v                              v
Iw6.logEvent()           queueMicrotask replay
    |
    v
GrowthBook.logEvent()
    |
    v
1P Event Logger (aT6)
    |
    v
OTel Logger ("com.anthropic.claude_code.events")
    |
    v
BatchLogRecordProcessor
    |
    v
Custom HTTP Exporter ──> POST https://api.anthropic.com/api/claude_code/metrics
    |                         |
    v (on failure)            v (retry)
1p_failed_events.*.json  Exponential backoff
in ~/.claude/statsig/
```

```
Feature Flag Check
    |
    v
M8("tengu_flag", default)
    |
    ├──> Check local override (cr6())
    ├──> Check cached GrowthBook value (X1().cachedGrowthBookFeatures)
    └──> Async: fetch from GrowthBook remote eval
              |
              v
         POST https://api.anthropic.com/ (GB proxy)
              |
              v
         Cache in Statsig format at ~/.claude/statsig/
```
