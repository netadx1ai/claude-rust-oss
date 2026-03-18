# Sprint Summary: AG-UI Protocol + Dioxus Frontend + Env Aliases (v0.12.0)

**Date:** 2026-03-18
**Method:** W5H

---

## Who

- **Orchestrator**: Claude Sonnet 4.6 (main session)
- **Agent A** (ag_ui_types + ag_ui backend + integration tests): ~70k tokens / 25 tool uses
- **Agent B** (CLI wiring `ag-ui` subcommand): ~30k tokens / 12 tool uses
- **Agent C** (Dioxus WASM frontend `crates/claude-ui`): ~80k tokens / 35 tool uses
- **Manual fix pass**: composer borrow error, WASM type imports, `mod types` in main.rs
- **Total agent tokens**: ~180k tokens

---

## What

| Component | Description |
|-----------|-------------|
| `ag_ui_types.rs` | AG-UI protocol types: `RunEvent` (14 variants), `SessionInfo`, `RunRequest`, `Capabilities` |
| `ag_ui.rs` | axum SSE server: 5 routes, bearer auth, configurable via `ag_ui.toml` + env vars |
| `commands/ag_ui.rs` | `clauderust ag-ui` CLI subcommand with --port, --host, --config flags |
| `ag_ui_integration.rs` | 14 integration tests covering all endpoints, auth, and SSE event flow |
| `crates/claude-ui` | Dioxus 0.6 WASM crate: sidebar, session list, chat thread, tool-call blocks, permission modal, PWA |
| `env.rs` | `ANTHROPIC_*` + `CLAUDE_*` alias fallbacks for API key, base URL, model |

---

## Where

- Backend: `crates/claude-core/src/ag_ui.rs`, `ag_ui_types.rs`
- Tests: `crates/claude-core/tests/ag_ui_integration.rs`
- CLI: `crates/claude-cli/src/commands/ag_ui.rs`, `cli.rs`, `commands/mod.rs`
- Frontend: `crates/claude-ui/` (new crate, WASM target)
- Config: `crates/claude-config/src/env.rs`

---

## When

Session: 2026-03-18, continued from context-compacted prior session.

---

## Why

- AG-UI protocol enables any UI (mobile app, web, desktop) to connect to a running clauderust instance and control it via SSE streaming — standard interface for AI agent frontends
- Dioxus WASM frontend allows managing many remote clauderust instances from a single hub page, including session history, live streaming, tool-call inspection, and permission approval — key for team/enterprise usage
- `ANTHROPIC_API_KEY` alias support removes friction for users migrating from JS Claude Code or any project that already sets the Anthropic SDK env vars

---

## How

1. **Phase 1**: Wrote AG-UI protocol types mirroring the spec (SCREAMING_SNAKE_CASE JSON tags via serde)
2. **Phase 2**: Built axum server with SSE streaming using `axum::response::sse::Sse` + `tokio::sync::mpsc`
3. **Phase 3**: Wired `clauderust ag-ui` CLI subcommand via clap
4. **Phase 4**: Integration tests using real HTTP (reqwest) against embedded server
5. **Phase 5**: Dioxus 0.6 WASM frontend — multi-instance hub, gloo-net for SSE, gloo-storage for persistence
6. **Phase 6**: Fixed WASM incompatibility (claude-core has native deps) by duplicating types locally in `crates/claude-ui/src/types.rs`
7. **Phase 7**: Fixed Rust 2024 `unsafe` requirement for `set_var`/`remove_var` in tests
8. **Phase 8**: Commit, push, PR #4, auto-merged to main

---

## Token Totals

| Phase | Tokens |
|-------|--------|
| AG-UI backend (A) | ~70k |
| CLI wiring (B) | ~30k |
| Dioxus frontend (C) | ~80k |
| Orchestration + fixes | ~40k |
| **Total** | **~220k** |
