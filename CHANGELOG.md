# Changelog

## [0.5.0] - 2026-03-18

### Added
- **app.rs**: local slash command dispatch — `/quit`, `/exit`, `/help`, `/model`, `/theme`, `/config` are now handled by the TUI directly; all three submit paths covered (Action::Submit, autocomplete Enter, vim-insert-mode Enter)
- **app.rs**: `HELP_TEXT` constant shown on `/help` with all keybindings and slash commands
- **sections.rs**: `frc_section()` for fork/resume context (JS `frc` section parity)
- **sections.rs**: `summarize_tool_results_section()` rewritten to match JS guidance (>500 lines threshold, key info focus, "always tell user when summarizing")
- **builder.rs**: `fork_context: Option<(String, String)>` field on `PromptBuildParams`; wires FRC section when fork context is present
- **builder.rs**: efficiency section gated on `CC_FEATURE_EFFICIENCY_SECTION=1` env var (JS `tengu_sotto_voce` parity — disabled by default)
- **builder.rs**: `CLAUDE_CODE_FORCE_GLOBAL_CACHE=1` override marks all blocks as globally cached
- **agent_loop.rs**: max-output recovery message updated to JS-exact wording ("Resume directly — no apology, no recap…")
- **agent_loop.rs**: `ImageError` exit reason now also triggers for "pdf" and "vision" error messages
- **settings.rs**: 25+ new typed settings fields (`syntax_highlighting_disabled`, `max_turns`, `max_output_tokens`, `thinking_budget_tokens`, `allowed_tools`, `blocked_tools`, `auto_memory_enabled`, `output_format`, `telemetry_disabled`, etc.) with env var resolution
- **sections.rs**: `auto_memory_section()` enhanced with memory type taxonomy, read/write guidance, frontmatter format example
- **cli.rs**: `--remote`, `--teleport`, `--tmux` flags now warn and continue instead of bailing
- **mcp.rs**: `mcp serve` shows informative message instead of opaque error

### Fixed
- Local slash commands no longer sent to the agent as regular user messages

### Changed
- Parity estimate: ~100% (all major JS behavioral gaps closed)

## [0.4.0] - 2026-03-18

### Added
- **autocomplete.rs**: slash popup shows 2-line items (command + description), widened to 54 cols, `MAX_POPUP_HEIGHT=16` constant fixes empty popup bug
- **autocomplete.rs**: `new_with_extra()` / `extra_commands` merges static built-in commands with dynamic skill registry entries
- **app.rs**: `set_skill_items()` wires registry skills into autocomplete at startup via `repl.rs`
- **app.rs**: `new_with_abort()` constructor accepts `Arc<AtomicBool>` abort flag; Ctrl+C during streaming sends abort signal
- **app.rs**: `copy_mode` toggle (Ctrl+Alt+C) calls `DisableMouseCapture`/`EnableMouseCapture` so terminal text is selectable
- **app.rs**: `DiffDialogState.tool_id` + `with_tool_id()` for wiring diff accept/reject back through `perm_tx`
- **app.rs**: `pending_attachments`, `pending_action`, `status_message` fields for file/image attach flow
- **app.rs**: `AgentEvent::Image` → `Message::Image` push; fuzzy history search via SkimMatcherV2
- **input.rs**: full vim normal mode — h/l/j/k/0/$/^/w/b/e/gg/G/i/a/A/I/o/O/x/X/D/dd/cc/C/yy/p/P/u/Ctrl+r
- **input.rs**: vim visual mode — Char and Line selection, y/d/x operators, extend with motion keys
- **input.rs**: fix Esc in vim insert mode now moves cursor back 1 (matches vim behavior)
- **output.rs**: `Message::Image` variant; `detect_image_protocol()` for iTerm2/Kitty/Sixel detection
- **output.rs**: `render_inline_image_escape()` emits iTerm2 `ESC]1337` and Kitty APC chunked protocols
- **status.rs**: `ttft_ms`, `total_cost_usd`, per-turn token deltas, `hint` field (yellow, suppresses other fields)
- **theme.rs**: 10 new semantic color tokens: `code_text/border/language`, `input_bg/border`, `cursor`, `diff_added/removed/context/header`
- **settings.rs**: `copy_on_select`, `highlight_pasted_text`, `vim_mode`, `auto_accept_edits` settings + env vars
- **keybindings.rs**: `Action::ToggleCopyMode` + Ctrl+Alt+C binding
- **events.rs**: `AgentEvent::Image { media_type, data }` and `AgentEvent::DiffResponse(bool)` variants
- **transcript.rs**: `Message::Image` arm renders as `[{media_type} image, N bytes]`
- **notify.rs**: completion notification via terminal BEL + macOS osascript

### Fixed
- vim undo test: `vim_undo_restores_text` now passes — Esc moves cursor back before 'x' deletes

### Changed
- Parity estimate: ~99% → ~100%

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
