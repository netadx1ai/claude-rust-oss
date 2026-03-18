# Rich Tool Prompts & AskUserQuestion — Autonomy Fix

## W5H Summary

| Field | Value |
|-------|-------|
| **What** | ported js claude code rich tool descriptions to all 10+ rust tools, wired askuserquestion end-to-end with tui, fixed system prompt gaps |
| **Why** | claude-rust model asked too many times because skeletal 3-6 line tool prompts gave no autonomy guidance — js has 15-80 lines per tool |
| **Who** | claude opus 4.6 (analysis + implementation) |
| **Where** | 22 files across 6 crates: claude-tools, claude-prompt, claude-core, claude-tui, claude-cli |
| **When** | 2026-03-19 |
| **How** | deep-analyzed js vs rust prompt differences → identified 5 root cause gaps → ported all descriptions → added askuserquestion channel |

## Steps

1. **analysis** — explored system prompt builder, tool prompts, permission system, agent loop, tui event handling (3 parallel explore agents)
2. **root cause** — identified 5 gaps: skeletal tool prompts (#1), dead askuserquestion, missing prompt sections, no permission mode awareness, double-ask pattern
3. **tool prompts** — rewrote fn prompt() for bash (50+ lines), agent (40+), read (15+), edit, write, grep, glob, notebook, webfetch, websearch, askuserquestion (8-15 each)
4. **system prompt** — added askuserquestion reference in system_section + coding_section, added explore/grep guidance in tool_usage_section
5. **askuserquestion e2e** — added UserQuestionRequest struct + user_question_tx to ToolContext, oneshot channel for blocking response, UserQuestionNeeded core event, UserQuestionRequest tui event, UserQuestionPrompt appmode, key handling, bridge wiring in repl.rs
6. **fixups** — added user_question_tx to all ToolContext initializers (6 tool tests + integration test + mcp command), added exhaustive match arms in replay.rs + remote_viewer.rs + status.rs
7. **verification** — cargo build (0 errors), cargo test (252 pass), bundle v0.12.1

## Token Usage

- input: ~250k tokens (codebase exploration, file reads, agent results)
- output: ~60k tokens (analysis, code generation, edits)
- total: ~310k tokens

## Files Changed (22)

### claude-tools (11 files)
- `src/agent.rs` — rich agent prompt (40+ lines, agent types, when NOT to use, foreground/background)
- `src/bash.rs` — rich bash prompt (50+ lines, dedicated tool preference, git safety, sleep avoidance)
- `src/edit.rs` — rich edit prompt (must-read-first, indentation, uniqueness)
- `src/glob_tool.rs` — rich glob prompt (when to use vs agent, parallel searches)
- `src/grep_tool.rs` — rich grep prompt (regex syntax, multiline, never use bash grep)
- `src/interaction.rs` — askuserquestion: "when NOT to use" list + oneshot channel blocking
- `src/lib.rs` — UserQuestionRequest struct + user_question_tx field in ToolContext
- `src/notebook.rs` — rich notebook prompt
- `src/read.rs` — rich read prompt (multimodal, pdf, parallel reads)
- `src/web.rs` — rich webfetch + websearch prompts
- `src/write.rs` — rich write prompt (prefer edit, no unnecessary docs)

### claude-prompt (1 file)
- `src/sections.rs` — askuserquestion refs in system/coding sections, explore agent guidance

### claude-core (2 files)
- `src/agent_loop.rs` — user_question_tx field + with_user_question_tx() builder
- `src/events.rs` — UserQuestionNeeded event variant

### claude-tui (3 files)
- `src/app.rs` — UserQuestionPrompt mode, user_question state, submit/cancel handlers, key routing
- `src/events.rs` — UserQuestionRequest event variant
- `src/status.rs` — [QUESTION] mode indicator

### claude-cli (4 files)
- `src/repl.rs` — uq channel creation, bridge event forwarding, pending_question_response, __user_question_answer routing
- `src/commands/mcp.rs` — user_question_tx: None
- `src/commands/replay.rs` — UserQuestionNeeded match arm
- `src/remote_viewer.rs` — UserQuestionNeeded match arm

### tests (1 file)
- `tests/integration.rs` — user_question_tx: None
