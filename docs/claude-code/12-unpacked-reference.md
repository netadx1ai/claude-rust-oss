# 12 — Unpacked Bundle Reference

> Guide to the extracted and structured JS source files from Claude Code v2.1.75.

---

## Directory Layout

```
unpacked/
├── cli.beautified.js          513,577 lines — full beautified bundle
├── sdk-tools.d.ts             TypeScript type definitions (all tool I/O schemas)
├── split.js                   Node.js script that created the modules/
├── extracted/                 Detailed markdown analysis per subsystem
│   ├── 01-agent-loop.md       Agent loop deep dive (29 KB)
│   ├── 02-tool-system.md      Tool catalog, dispatch, schemas (31 KB)
│   ├── 03-prompt-engine.md    Prompt assembly pipeline (38 KB)
│   ├── 04-permissions-state.md Permission system + state persistence (36 KB)
│   ├── 05-subagents-skills.md Sub-agents + skill/plugin system (30 KB)
│   └── 06-mcp-tui.md         MCP client + TUI architecture (33 KB)
└── modules/                   Structured module files (28 files)
    ├── README.md              Module map, identifier table, usage guide
    ├── INDEX.md               Full line-range details (3,125 lines)
    ├── 00-bootstrap.js        Module system, ESM shim
    ├── 01-anthropic-sdk.js    Anthropic SDK client
    ├── 02-sse-stream.js       SSE parsing + delta accumulation
    ├── 03-agent-loop.js       Main while(true) loop
    ├── 04-tool-dispatch.js    Tool orchestrator
    ├── 05-tool-bash.js        Bash tool + sandbox
    ├── 06-tool-files.js       Read/Edit/Write tools
    ├── 07-tool-search.js      Glob + Grep tools
    ├── 08-tool-agent.js       Agent tool
    ├── 09-tool-web.js         WebFetch + WebSearch
    ├── 10-tool-misc.js        Notebook, Todo, Task, etc.
    ├── 11-tool-search-deferred.js  ToolSearch (deferred loading)
    ├── 12-permissions.js      Permission system (26K lines)
    ├── 13-prompt-engine.js    System prompt assembly
    ├── 14-claude-md.js        CLAUDE.md chain
    ├── 15-skills.js           Skill system
    ├── 16-hooks.js            Hook system
    ├── 17-mcp.js              MCP client (20K lines)
    ├── 18-session.js          Session persistence
    ├── 19-settings.js         Settings system
    ├── 20-tui.js              TUI / React / Ink (69K lines)
    ├── 21-cli.js              CLI / Commander
    ├── 22-telemetry.js        Telemetry (58K lines)
    ├── 23-compaction.js       Context compaction
    ├── 24-auth.js             Authentication
    ├── 25-subagents.js        Sub-agents + teams
    └── 99-remainder.js        Unmatched code (bundled libraries)
```

---

## How to Navigate

### By feature
1. Identify the subsystem in the module map (see `modules/README.md`)
2. Open the corresponding module file
3. Search for the minified identifier (see identifier tables)
4. Line prefixes like `/* 375765 */` map to the original `cli.beautified.js`

### By line number
If you have a line number from `cli.beautified.js`:
```bash
sed -n '375765p' unpacked/cli.beautified.js
```

### By identifier
```bash
grep -n "VuY" unpacked/modules/03-agent-loop.js | head
```

---

## Relationship to Rust Crates

Each JS module maps to one or more Rust crates in `crates/`:

| JS Module(s) | Rust Crate | Lines |
|--------------|-----------|-------|
| 01, 02 | `claude-api` | 2,378 |
| 03, 04, 23, 25 | `claude-core` | 2,161 |
| 05–11 | `claude-tools` | 4,087 |
| 12 | `claude-permissions` | 1,931 |
| 13, 14 | `claude-prompt` + `claude-config::claude_md` | 961 + incl. |
| 15, 16 | `claude-skills` | 1,023 |
| 17 | `claude-mcp` | 985 |
| 18, 19, 24 | `claude-config` | 2,393 |
| 20 | `claude-tui` | 2,017 |
| 21 | `claude-cli` | 1,112 |
| 22 | (deferred) | — |
