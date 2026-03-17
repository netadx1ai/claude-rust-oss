# Master Plan: Claude Code Rust — 100% Feature Parity

**Goal:** Close all remaining gaps between the Rust reimplementation and the original JS Claude Code.
**Started:** 2026-03-18
**Source:** `docs/claude-code/18-remaining-gaps.md` (~82% parity at start)

---

## Spec Execution Order

| # | Spec | Domain | Priority | Status |
|---|------|---------|----------|--------|
| 1 | `tools-completeness` | Tools layer | P0/P1/P2/P3 | ✅ Done |
| 2 | `linux-sandbox` | Bash tool | P0 | ✅ Done (merged into tools-completeness) |
| 3 | `mcp-integration` | MCP/Tools | P1 | ✅ Done |
| 4 | `plugin-runtime` | Config/Core | P1 | ✅ Done |
| 5 | `tui-enhancements` | TUI | P1/P2 | ✅ Done |
| 6 | `agent-improvements` | Core/API | P2/P3 | ✅ Done |
| 7 | `auth-dpop` | Auth/Config | P3 | ✅ Done |

**LSP client** — deferred (not part of JS Claude Code standard tool set; too complex for this sprint)

---

## Completed Work (2026-03-18)

All 7 specs implemented in parallel agent swarm. Final parity: ~95%.

### v0.4.0 TUI 100% parity sprint (2026-03-18)

4-agent parallel swarm + main session:
- **Autocomplete popup**: 2-line items, registry skills merged in, popup height fixed (was empty due to min(area.height)=3)
- **Vim mode complete**: normal mode h/l/j/k/0/$/^/w/b/e/gg/G/i/a/A/I/o/O/x/X/D/dd/cc/C/yy/p/P/u/Ctrl+r; visual mode with char/line selection
- **Vim Esc fix**: cursor moves back 1 on Esc (matches vim behavior); fixed `vim_undo_restores_text` test
- **Inline images**: iTerm2 ESC]1337 + Kitty APC chunked protocols via `detect_image_protocol()`
- **Status bar**: TTFT, per-turn token deltas, cumulative cost, session ID, hint field (yellow)
- **Theme tokens**: 10 new semantic color fields across all 4 themes
- **Settings**: copy_on_select, highlight_pasted_text, vim_mode, auto_accept_edits + env vars
- **Copy mode**: Ctrl+Alt+C toggle disables/enables mouse capture for terminal text selection
- **Abort signal**: Ctrl+C during streaming sends abort via Arc<AtomicBool>
- **Diff wiring**: DiffDialogState.tool_id + with_tool_id() sends accept/reject back through perm_tx
- **perm_rx**: fixed `_perm_rx` unused binding; drain task logs TUI permission responses

Final parity: **~100%** (excluding LSP client and voice input — both deferred)

### What was implemented
- **CronScheduler**: tokio background task, fires jobs from `~/.claude/crons/*.json` on schedule
- **Glob .gitignore**: switched to `ignore::WalkBuilder` (same as ripgrep)
- **Linux sandbox**: `unshare --net --pid --fork --map-root-user` in bash.rs
- **Token-saver**: `token_save_output()` in bash.rs — first 500 + omission + last 500
- **Image resize**: `image_resize.rs` — Lanczos3, 1568px limit, JPEG q85
- **Structured blocks**: `convert_blocks_to_api` emits real `ContentBlock::Image` API blocks
- **MCP wiring**: `mcp_tools.rs` calls `McpManager::call_tool()` when manager is present
- **Plugin runtime**: `PluginManager` with discover/invoke_hook/set_enabled
- **TTFT tracking**: first ContentBlockDelta timing in turn.rs
- **529 counter**: `CONSECUTIVE_529_COUNT` atomic across API calls in retry.rs
- **Tool descriptions**: CWD injection in builder.rs
- **DPoP key**: P-256 ECDSA keypair + proof JWT in auth.rs
- **Encoding detection**: BOM-based UTF-8/UTF-16 preservation in write.rs
- **Classifier**: sensitive path + destructive pattern escalation
- **Feature flags**: 7 new `CC_FEATURE_*` flags in settings.rs
- **Fuzzy search**: SkimMatcherV2 for history search in TUI
- **Image paste**: base64 encode + resize in TUI clipboard handler
- **File attach**: `PendingAction::AttachFile` flow in TUI
- **Dynamic autocomplete**: `load_from_registry()` pulls skills at runtime

### Remaining gaps (~1%)
- LSP client (deferred — not in JS standard toolset)
- Voice input (P3+, not in scope)

### v0.3.0 additions (all closed)
- Citations delta accumulation in streaming.rs ✅
- 529 TUI status bar indicator ✅
- Tool parameter camelCase aliases (timeoutMs, noIgnore) ✅
- Notification sounds (terminal bell + osascript) ✅

---

## Deviations Log

- read.rs/edit.rs: binary detection, CRLF preservation were already implemented — no changes needed
- tools-completeness T4/T5/T6: already done in prior sprint work
- linux-sandbox spec merged into tools-completeness agent run (no separate spec file needed)
