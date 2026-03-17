# Changelog

## [0.3.0] - 2026-03-18

### Added
- **streaming.rs**: `citations_delta` SSE events now accumulate into `TextBlock.citations` field
- **status.rs**: yellow `⚠ Nx529` indicator in TUI status bar when consecutive 529 count > 0
- **bash.rs**: `timeoutMs` camelCase alias in `normalize_bash_input`
- **glob_tool.rs**: `noIgnore` alias via new `normalize_glob_input()`
- **notify.rs**: `notify_completion()` — terminal BEL + macOS `osascript` system notification
- **app.rs**: notification fired on `AssistantDone` when `notifications_enabled` is true
- **repl.rs**: `notifications_enabled` wired from settings into `App::new()`
- **types.rs**: `citations: Vec<serde_json::Value>` field on `TextBlock`

### Changed
- Parity estimate: ~95% → ~99%

## [0.2.0] - 2026-03-18

### Added
- **CronScheduler**: tokio background task reads `~/.claude/crons/*.json`, fires jobs on schedule, logs to `<name>.log`
- **glob_tool**: replaced `glob` crate with `ignore::WalkBuilder` — now respects `.gitignore`, `.ignore`, `.git/info/exclude`
- **image_resize.rs**: new helper, Lanczos3 proportional resize at 1568px limit, JPEG q85 / PNG lossless
- **bash.rs token-saver**: `token_save_output()` — first 500 + `[...N chars omitted...]` + last 500 when output > 2000 chars
- **bash.rs linux sandbox**: `unshare --net --pid --fork --map-root-user` namespace isolation on Linux
- **agent_loop.rs**: `convert_blocks_to_api` now emits real `ContentBlock::Image` API blocks instead of `[Image: ...]` placeholder
- **mcp_tools.rs**: wired to `McpManager::call_tool()` for real MCP server routing
- **plugin.rs**: `PluginManager` with `discover_plugins()`, `invoke_hook()`, `set_enabled()` lifecycle
- **turn.rs**: TTFT (time-to-first-token) tracking on first `ContentBlockDelta`
- **retry.rs**: `CONSECUTIVE_529_COUNT` atomic — cross-call backoff multiplier (1×/2×/4×)
- **builder.rs**: CWD-injected tool descriptions for Bash, Glob, Grep, Read, Edit, Write
- **auth.rs**: `DpopKeyPair` — P-256 ECDSA keypair + `create_proof()` DPoP JWT for enterprise OAuth
- **write.rs**: BOM-based encoding detection (UTF-8/UTF-16LE/UTF-16BE), preserves encoding on write
- **classifier.rs**: `compute_permission_level()` — escalates for sensitive paths (`.ssh`, `.aws`) and destructive patterns (`rm -rf`, `dd if=`)
- **settings.rs**: 7 new `CC_FEATURE_*` env-var feature flags
- **app.rs (TUI)**: fuzzy history search via `SkimMatcherV2`, image paste with auto-resize, `PendingAction::AttachFile` flow
- **autocomplete.rs**: `load_from_registry()` — dynamic slash command discovery from skills registry at runtime
- **p256 crate**: added for DPoP key operations
- **fuzzy-matcher crate**: added for TUI history search

### Changed
- Workspace Cargo.toml: added `image = "0.25"`, `cron = "0.13"`, `p256 = "0.13"` dependencies
- Parity estimate: ~82% → ~95%

## [0.1.0] - 2026-03-18

### Added
- Initial Rust reimplementation of Claude Code (~82% JS parity)
- Agent loop with streaming tool execution, stop hook feedback, compaction
- OAuth PKCE browser flow + token refresh + macOS Keychain
- 5-tier settings merge with 60+ typed fields
- TUI with ratatui: 12 AppMode variants, 7 themes, 18 keybinding contexts, all overlays
- Tools: Bash (macOS seatbelt), Read, Edit, Write, Glob, Grep, MCP, Agent, Task, Web
- MCP transport layer (SSE + WebSocket)
- Permissions system with classifier and rule engine
- Skills registry with builtin commands
- Prompt engine with CLAUDE.md discovery and @include processing
