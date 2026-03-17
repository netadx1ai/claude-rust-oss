# Claude Code v2.1.75 — Unpacked Module Reference

> **Source**: `@anthropic-ai/claude-code` v2.1.75 (build 2026-03-13)
> **Method**: Beautified with `js-beautify`, then split by keyword/string matching
> **Original**: `cli.beautified.js` — 513,577 lines, ~12MB single ESM bundle

---

## How This Was Created

1. The minified `cli.js` bundle was beautified → `cli.beautified.js` (513K lines)
2. A Node.js script (`split.js`) grepped for characteristic strings/patterns per subsystem
3. Each match was extracted with ±50 lines of context
4. Overlapping ranges were merged; results saved per module file
5. Each line is prefixed with `/* <original_line_number> */` for cross-reference

**Note**: Modules overlap — the same code may appear in multiple files when it matches
multiple keyword categories. This is intentional for readability.

---

## Module Map

### Core Engine

| # | File | Size | Lines | Description |
|---|------|------|-------|-------------|
| 00 | `00-bootstrap.js` | 21 KB | 600 | Module system (`E()`, `N1()`), ESM shim, `createRequire`, lazy init |
| 01 | `01-anthropic-sdk.js` | 608 KB | 12,754 | Anthropic SDK client, `messages.create()`, headers (`x-api-key`, `anthropic-version`), `APIError` class, rate limit handling |
| 02 | `02-sse-stream.js` | 473 KB | 9,137 | SSE parser (`message_start` → `message_stop`), `content_block_delta`, text/thinking/tool_use accumulation, stream watchdog |
| 03 | `03-agent-loop.js` | 839 KB | 18,061 | **Main loop** `VuY()` — while(true), turn state (`J`), API call → stream → tool dispatch → continue/exit, attachment collection |
| 04 | `04-tool-dispatch.js` | 249 KB | 5,159 | `Qk1()` tool orchestrator, `ol6()`/`eIY()` single-tool pipeline, concurrency grouping, `Pi6` streaming executor |

### Tools

| # | File | Size | Lines | Description |
|---|------|------|-------|-------------|
| 05 | `05-tool-bash.js` | 408 KB | 8,567 | BashTool: `sandbox-exec` seatbelt profiles, command execution, background tasks, timeout, output truncation |
| 06 | `06-tool-files.js` | 221 KB | 2,201 | Read/Edit/Write tools: `file_path`, line numbers, `old_string`/`new_string`, mtime checks, fuzzy path correction |
| 07 | `07-tool-search.js` | 62 KB | 1,330 | GlobTool + GrepTool: vendored ripgrep binary, `files_with_matches`/`content`/`count` modes, mtime sorting |
| 08 | `08-tool-agent.js` | 95 KB | 1,795 | AgentTool: `subagent_type`, `isolation: "worktree"`, `run_in_background`, agent resume by ID |
| 09 | `09-tool-web.js` | 98 KB | 2,050 | WebFetchTool (HTTP GET + content extraction) + WebSearchTool (server-side search) |
| 10 | `10-tool-misc.js` | 380 KB | 7,121 | NotebookEdit, TodoWrite, TaskOutput, TaskStop, AskUserQuestion, ExitPlanMode, Config, Worktree, SendMessage |
| 11 | `11-tool-search-deferred.js` | 95 KB | 1,922 | ToolSearch: `select:Name1,Name2`, keyword scoring, `tool_reference` content blocks, `<available-deferred-tools>` |

### Permission & Prompt

| # | File | Size | Lines | Description |
|---|------|------|-------|-------------|
| 12 | `12-permissions.js` | 1.2 MB | 26,092 | **Largest module** — 6 permission modes, rule parsing (`Bash(git push:*)`), 2-stage auto-mode classifier, permission UI, always-allow/deny |
| 13 | `13-prompt-engine.js` | 484 KB | 9,756 | System prompt assembly (`x0()`), 14 sections, prompt combiner (`Bg()`), tool descriptions (`nR1()`), cache scope, effort/thinking |
| 14 | `14-claude-md.js` | 249 KB | 3,707 | CLAUDE.md discovery chain (Managed→User→Project→Local→AutoMem→TeamMem), `@include`, frontmatter, 40K char limit |

### Extensions

| # | File | Size | Lines | Description |
|---|------|------|-------|-------------|
| 15 | `15-skills.js` | 231 KB | 4,677 | Skill registration (`lw()`), SKILL.md loader, slash commands, `$ARGUMENTS` substitution, conditional activation |
| 16 | `16-hooks.js` | 410 KB | 8,498 | Hook system: PreToolUse, PostToolUse, Stop, SubagentStop, Init — `blockingError` cancellation, shell execution |
| 17 | `17-mcp.js` | 1.0 MB | 20,373 | MCP client: 8 transports (stdio, SSE, HTTP, WS), `tools/list`, `mcp__server__tool` naming, OAuth PKCE, instruction pools |

### State & Persistence

| # | File | Size | Lines | Description |
|---|------|------|-------|-------------|
| 18 | `18-session.js` | 697 KB | 14,510 | JSONL session files, `parentUuid` tree structure, resume/fork/teleport, file checkpointing (rewind) |
| 19 | `19-settings.js` | 780 KB | 16,350 | 5-tier settings merge (user < project < local < flag < policy), 30+ settings, `settings.json` I/O |
| 23 | `23-compaction.js` | 274 KB | 5,574 | Context management: microcompact, autocompact (threshold = window - output - 13K), reactive compact, `TG6()` summarizer |

### Interface

| # | File | Size | Lines | Description |
|---|------|------|-------|-------------|
| 20 | `20-tui.js` | 3.2 MB | 69,270 | **Largest** — React/Ink TUI, 18 keybinding contexts, 7 themes, markdown renderer, flexbox layout, all UI components |
| 21 | `21-cli.js` | 1.1 MB | 21,923 | Commander.js CLI: `--model`, `--print`, `--resume`, `--system-prompt`, subcommands (mcp, config, update) |
| 24 | `24-auth.js` | 1.1 MB | 22,524 | Authentication: API key, OAuth (PKCE + dynamic client registration), macOS Keychain, session tokens |
| 25 | `25-subagents.js` | 433 KB | 6,398 | Sub-agent types (general-purpose, Explore, Plan), team/swarm orchestration, SendMessage, worktree isolation |

### Telemetry & Other

| # | File | Size | Lines | Description |
|---|------|------|-------|-------------|
| 22 | `22-telemetry.js` | 3.0 MB | 58,631 | Telemetry: 738+ `tengu_*` events, GrowthBook/Statsig feature flags, OpenTelemetry, error reporting |
| 99 | `99-remainder.js` | 1.3 MB | 264,233 | Everything not matched — mostly bundled libraries (React, Ink, Zod, Commander, etc.) |

---

## Cross-Reference: Module → Rust Crate

| JS Module | Rust Crate | Status |
|-----------|-----------|--------|
| 00-bootstrap | N/A (Rust has no module shimming) | — |
| 01-anthropic-sdk | `claude-api` | ✅ 2,378 lines |
| 02-sse-stream | `claude-api::streaming` | ✅ included |
| 03-agent-loop | `claude-core::agent_loop` | ✅ 2,161 lines |
| 04-tool-dispatch | `claude-core::dispatch` | ✅ included |
| 05-tool-bash | `claude-tools::bash` | ✅ 375 lines |
| 06-tool-files | `claude-tools::{read,edit,write}` | ✅ ~880 lines |
| 07-tool-search | `claude-tools::{glob_tool,grep_tool}` | ✅ ~465 lines |
| 08-tool-agent | `claude-tools::agent` | ✅ 165 lines |
| 09-tool-web | `claude-tools::web` | ✅ 340 lines |
| 10-tool-misc | `claude-tools::{notebook,task,interaction,worktree}` | ✅ ~1,050 lines |
| 11-tool-search-deferred | `claude-tools::search` | ✅ 228 lines |
| 12-permissions | `claude-permissions` | ✅ 1,931 lines |
| 13-prompt-engine | `claude-prompt` | ✅ 961 lines |
| 14-claude-md | `claude-config::claude_md` | ✅ included |
| 15-skills | `claude-skills` | ✅ 1,023 lines |
| 16-hooks | `claude-skills::hooks` | ✅ included |
| 17-mcp | `claude-mcp` | ✅ 985 lines |
| 18-session | `claude-config::session` | ✅ included |
| 19-settings | `claude-config::settings` | ✅ included |
| 20-tui | `claude-tui` | ✅ 2,017 lines |
| 21-cli | `claude-cli` | ✅ 1,112 lines |
| 22-telemetry | (deferred — optional) | ⏳ |
| 23-compaction | `claude-core::compaction` | ✅ included |
| 24-auth | `claude-config::auth` | ✅ included |
| 25-subagents | `claude-core::subagent` | ✅ included |

---

## Key Identifiers (Minified → Meaning)

Extracted from the bundle analysis. Use these to navigate the module files:

### Core Loop
| Minified | Meaning | Module |
|----------|---------|--------|
| `VuY` | Main agent loop (async generator) | 03 |
| `aR` | Entry wrapper with task tracking | 03 |
| `HT6` | `callModel` — streams API call | 03 |
| `GZq` | Core request builder + streaming | 03 |
| `Qk1` | Tool dispatch — iterates tool_use blocks | 04 |
| `ol6` | Single tool execution with hooks | 04 |
| `Pi6` | Streaming tool executor (concurrent) | 04 |

### API & Streaming
| Minified | Meaning | Module |
|----------|---------|--------|
| `KI` | Anthropic client constructor | 01 |
| `Y4` | `APIError` class | 01 |
| `gX1` | Retry wrapper (529/overload handling) | 01 |
| `Lz6` | Usage merger (message_start + message_delta) | 02 |
| `Bg6` | Cost calculation per API call | 02 |

### Tools
| Minified | Meaning | Module |
|----------|---------|--------|
| `j4` | BashTool object | 05 |
| `E9` | ReadTool (FileRead) object | 06 |
| `iX` | EditTool (FileEdit) object | 06 |
| `pX` | WriteTool (FileWrite) object | 06 |
| `Ug` | GlobTool object | 07 |
| `yb` | GrepTool object | 07 |
| `EW6` | AgentTool object | 08 |
| `Yp6` | ToolSearchTool object | 11 |
| `pg` | Master tool array function | 04 |

### Prompt & Config
| Minified | Meaning | Module |
|----------|---------|--------|
| `x0` | System prompt builder entry point | 13 |
| `Bg` | Prompt combiner (agent/custom/default) | 13 |
| `xq` | Prompt string array joiner | 13 |
| `TE1` | System-reminder injector | 14 |
| `GO` | CLAUDE.md discovery function | 14 |
| `lw` | Skill registration function | 15 |
| `gA` | Zustand store setter | 19 |
| `M1` | Zustand store selector | 19 |

### Telemetry & Misc
| Minified | Meaning | Module |
|----------|---------|--------|
| `d` | Telemetry event dispatch | 22 |
| `M8` | Feature flag check (non-blocking) | 22 |
| `tE1` | Feature flag check (blocking/await) | 22 |
| `w1` | Chalk (terminal colors) | 20 |

---

## How to Use These Files

**Finding a specific feature**: Use the module map above to identify the right file,
then search within it. Line number prefixes (e.g., `/* 375765 */`) map back to the
original `cli.beautified.js`.

**Understanding a function**: Find its minified name in the identifier table above,
then grep the corresponding module file.

**Tracing a flow**: Start from the agent loop (03), follow tool dispatch (04),
then into the specific tool module (05-11).

**Example — trace a Bash command execution**:
```
03-agent-loop.js: VuY() → API call → tool_use block
04-tool-dispatch.js: Qk1() → ol6() → eIY()
12-permissions.js: T5z() → permission check
05-tool-bash.js: j4.call() → sandbox-exec → stdout/stderr
```

---

## See Also

- `../extracted/` — Detailed markdown analysis docs per subsystem
- `../../docs/claude-code/` — High-level architecture documentation
- `../../docs/claude-code/11-rust-architecture.md` — Rust crate mapping
- `INDEX.md` — Full line-range details for every extraction (3,125 lines)
