# AG-UI + Dioxus Full Feature Sprint

**Date:** 2026-03-19
**Branch:** `feat/ag-ui-dioxus-full-features`

## W5H

- **What:** full ag-ui server extension + dioxus web app rewrite with 15 components
- **Why:** web app was missing most cli/tui features — only had basic chat with raw text
- **Who:** claude-code agent
- **When:** 2026-03-19
- **Where:** `crates/claude-core/src/ag_ui.rs`, `crates/claude-ui/` (17 files)
- **How:** pulldown-cmark for markdown, highlight.js via cdn, localstorage persistence, js custom events for keyboard shortcuts

## Server Changes (claude-core)

- `POST /ag-ui/session/:id/abort` — abort running session
- `DELETE /ag-ui/session/:id` — delete session
- forward `StreamingThinking` → custom `thinking_delta` events
- forward `UsageUpdate` → custom `usage_update` events
- include tool result text + error flag in `ToolCallEnd`
- forward `Compacting/CompactionDone` → custom `status` events
- truncate tool results at 10K chars

## New Dioxus Components (7)

| Component | Purpose |
|-----------|---------|
| `markdown.rs` | pulldown-cmark → html, auto-highlight via mutationobserver |
| `thinking.rs` | collapsible reasoning block with streaming dots |
| `diff_viewer.rs` | unified diff with colored +/- lines |
| `command_palette.rs` | ctrl+k palette, fuzzy filter, keyboard nav |
| `settings.rs` | dark/light theme, model, effort, toggles |
| `toast.rs` | auto-dismiss notifications (5s) |
| `search.rs` | ctrl+f search with match count |

## Rewritten Components (8)

| Component | Key Changes |
|-----------|-------------|
| `composer.rs` | slash commands + autocomplete, abort button, persistence |
| `message.rs` | markdown rendering, thinking blocks, copy button, search highlight |
| `tool_call.rs` | result display, error states, diff rendering, json pretty-print |
| `thread.rs` | auto-scroll, scroll-to-bottom button, scroll lock |
| `status_bar.rs` | token usage, cost, model name, settings button |
| `sidebar.rs` | delete instance, theme toggle, password fields |
| `session_list.rs` | auto-fetch, refresh, delete, load persisted messages |
| `permission.rs` | backdrop click reject, accessibility |

## Stats

- 2,784 lines (from 1,076)
- 47 files changed, 2,118 insertions, 223 deletions
- ~150k input tokens, ~40k output tokens
