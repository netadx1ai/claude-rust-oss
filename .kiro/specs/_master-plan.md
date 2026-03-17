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
