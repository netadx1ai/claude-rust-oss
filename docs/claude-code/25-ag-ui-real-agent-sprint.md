# Sprint Summary: AG-UI Real Agent Loop + E2E Fixes

**Date:** 2026-03-18 → 2026-03-19
**Method:** W5H

---

## Who

- **Orchestrator**: Claude Opus 4.6 (1M context, single session)
- Spec-driven development + e2e-fix skill + simplify skill

---

## What

| PR | Description |
|----|-------------|
| #8 | claude-ui: dioxus 0.6→0.7, tailwind css v4, 13 lucide icons |
| #12 | wire composer→backend, add CORS to ag-ui server, mobile sidebar collapse |
| #14 | fix manifest.json + tailwind cdn config api |
| #15 | docs: changelog + sprint doc for e2e fixes |
| #16 | **replace ag-ui stub with real AgentLoop** — live claude api streaming |
| #17 | simplify: ReaderGuard, buffer drain O(n), JsResultExt trait, drop eventsource |

---

## Where

| Crate | Files Changed |
|-------|--------------|
| claude-ui | Cargo.toml, Dioxus.toml, index.html, main.css, app.rs, state.rs, ag_ui_client.rs, all 8 components |
| claude-core | ag_ui.rs (real agent loop, CORS, conversation extraction) |
| claude-core/tests | ag_ui_integration.rs (new_stub pattern) |
| claude-cli | commands/ag_ui.rs (async server init) |
| docs | 23-dioxus-07-tailwind-upgrade.md, 24-lessons-dioxus-07.md, 25-ag-ui-real-agent-sprint.md |

---

## When

Session: 2026-03-18 22:00 → 2026-03-19 01:30 (~3.5h)

---

## Why

- dioxus 0.6 incompatible with dx 0.7.3 CLI — couldn't dev with hot-reload
- ag-ui stub only echoed messages — useless for real usage
- frontend SSE client used `.text().await` which never resolves on SSE streams
- no CORS headers blocked cross-origin frontend→backend calls
- OAuth tokens require Claude Code system prompt prefix — 404 without it

---

## How

### Steps

1. **Dioxus 0.7 upgrade** — updated deps, migrated Signal API, created Dioxus.toml
2. **Tailwind CSS** — replaced 600 lines custom CSS with utility classes via CDN
3. **Lucide icons** — added dioxus-free-icons with 13 icons across all components
4. **E2E browser test** — agent-browser + Playwright found 5 issues
5. **Wired composer→backend** — `run_session()` + full `handle_run_event()` for all SSE event types
6. **Added CORS** — `tower-http CorsLayer` with `allow_origin(Any)` on ag-ui server
7. **Replaced stub with real agent** — `AgentLoop::new()` with auth, 15 tools, system prompt
8. **Fixed conversation locking** — extract before run, put back after (was deadlocking)
9. **Fixed model ID** — `claude-sonnet-4-5-20250929` (old ID returned 404)
10. **Rewrote SSE client** — `ReadableStream` incremental parsing instead of `.text().await`
11. **Simplify pass** — ReaderGuard RAII, buffer drain O(n), JsResultExt trait

### Token usage (estimated)

| Phase | Tokens |
|-------|--------|
| Dioxus upgrade + Tailwind + icons | ~50k |
| E2E browser testing (5 issues) | ~40k |
| Real agent loop wiring | ~60k |
| SSE client rewrite + simplify | ~30k |
| Docs, changelog, git ops | ~20k |
| **Total** | **~200k** |
