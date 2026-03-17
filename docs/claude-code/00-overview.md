# Claude Code Architecture — Reverse Engineering Reference

> **Target**: `@anthropic-ai/claude-code` v2.1.75 (build 2026-03-13)
> **Method**: Static analysis of bundled `cli.js` + `sdk-tools.d.ts` + runtime directory structure
> **Purpose**: Educational — understanding production AI agent CLI architecture

---

## Table of Contents

1. [Bundle Structure](#1-bundle-structure)
2. [Bootstrap & Entry Flow](#2-bootstrap--entry-flow)
3. [Agent Loop](#3-agent-loop)
4. [Prompt Construction](#4-prompt-construction)
5. [Tool System](#5-tool-system)
6. [Skill & Plugin System](#6-skill--plugin-system)
7. [Permission Model](#7-permission-model)
8. [Sub-Agent & Team Orchestration](#8-sub-agent--team-orchestration)
9. [CLI & TUI Layer](#9-cli--tui-layer)
10. [Session & State Management](#10-session--state-management)
11. [External Integrations](#11-external-integrations)
12. [Internal Conventions](#12-internal-conventions)

---

## 1. Bundle Structure

### Package Layout

```
@anthropic-ai/claude-code/
├── cli.js                 12MB   Single minified ESM bundle (all application code)
├── sdk-tools.d.ts         119KB  TypeScript type definitions for all tool I/O schemas
├── package.json                  ESM module, node>=18, bin: "claude" → cli.js
├── resvg.wasm             2.4MB  SVG → PNG rendering (for image output)
├── bun.lock                      Build lockfile (Bun is the bundler)
├── vendor/
│   ├── ripgrep/                  Vendored `rg` binaries for 6 platforms
│   │   ├── arm64-darwin/rg
│   │   ├── x64-darwin/rg
│   │   ├── arm64-linux/rg
│   │   ├── x64-linux/rg
│   │   ├── arm64-win32/rg.exe
│   │   └── x64-win32/rg.exe
│   └── tree-sitter-bash/         Native .node addons for bash parsing (6 platforms)
└── node_modules/@img/
    ├── sharp-darwin-arm64/        Native image processing addon
    └── sharp-libvips-darwin-arm64/  libvips shared libraries
```

### Build System

- **Bundler**: Bun (confirmed by `bun.lock`)
- **Output**: Single ESM file with `#!/usr/bin/env node` shebang
- **Strategy**: All TypeScript source → one minified JS file
- **Minification**: Variable names mangled, string literals preserved
- **Size**: ~14,814 lines, ~12MB

### Lazy Module System

The bundle uses a lazy initialization pattern instead of top-level imports:

```js
// E() — registers a lazy module initializer (runs once on first access)
var ModuleExports = {};
N1(ModuleExports, { funcA: () => implA, funcB: () => implB });
var ModuleInit = E(() => {
  // Dependencies evaluated here, not at load time
  dependency1();
  dependency2();
  // Module body...
});
```

- `E(initFn)` — wraps module init, deferred until first import
- `N1(target, getterMap)` — defines lazy named exports via Object.defineProperty getters
- This enables tree-shaking-like behavior at runtime — unused modules never initialize

---

## 2. Bootstrap & Entry Flow

### Exported Symbols

The bundle exports four symbols:
```js
export { startDeferredPrefetches, showSetupScreens, main, completeOnboarding }
```

### Startup Sequence

```
#!/usr/bin/env node
    │
    ▼
1. Early CLI parsing
   ├── --settings / --setting-sources (eagerly loaded before anything else)
   ├── Detect entrypoint (CLAUDE_CODE_ENTRYPOINT env)
   └── Detect "mcp" subcommand for MCP server mode
    │
    ▼
2. main()
   ├── Commander.js CLI configuration
   │   ├── Positional options, flags, subcommands
   │   ├── --model, --print, --resume, --continue
   │   ├── --system-prompt, --append-system-prompt
   │   ├── --permission-mode, --dangerously-skip-permissions
   │   ├── --tmux, --remote, --teleport
   │   └── Subcommands: mcp, config, update, etc.
   │
   ├── Authentication check
   │   ├── API key (ANTHROPIC_API_KEY env)
   │   ├── OAuth flow
   │   └── Session token (CLAUDE_CODE_SESSION_ACCESS_TOKEN)
   │
   ├── Session initialization
   │   ├── New session or resume (--resume / --continue)
   │   ├── Fork session (--fork)
   │   └── Teleport (remote session join)
   │
   ├── MCP client setup
   │   ├── Load .mcp.json configs
   │   ├── Enterprise MCP config
   │   └── Dynamic MCP from --mcp-config flag
   │
   └── TUI render (React/Ink)
       ├── Setup screens (onboarding, theme, permissions)
       └── Main conversation loop
```

---

## 3. Agent Loop

### Core Loop Architecture

```
┌──────────────────────────────────────────────────────┐
│                   CONVERSATION TURN                    │
│                                                        │
│  1. User Input (TUI text box or piped stdin)           │
│         │                                              │
│         ▼                                              │
│  2. Build Request                                      │
│     ├─ System prompt (x0 → TE1 → xq pipeline)         │
│     ├─ Messages array (conversation history)           │
│     ├─ Tools array (built-in + MCP + deferred refs)    │
│     ├─ Model selection (user preference or default)    │
│     └─ Config (max_tokens, thinking, effort)           │
│         │                                              │
│         ▼                                              │
│  3. API Call: POST /v1/messages (stream=true)          │
│         │                                              │
│         ▼                                              │
│  4. SSE Stream Processing (async iterator)             │
│     ├─ message_start    → init response state          │
│     ├─ content_block_start → new text/tool_use block   │
│     ├─ content_block_delta → stream text to TUI        │
│     ├─ content_block_stop  → finalize block            │
│     ├─ message_delta    → usage stats update           │
│     ├─ message_stop     → response complete            │
│     └─ ping             → keepalive (skip)             │
│         │                                              │
│         ▼                                              │
│  5. Process Response Content                           │
│     ├─ Text blocks → render to user                    │
│     ├─ Thinking blocks → render if verbose             │
│     └─ tool_use blocks → dispatch to tool system       │
│         │                                              │
│    ┌────┴────────────────────────────┐                 │
│    │ For each tool_use block:         │                 │
│    │  a) Permission check             │                 │
│    │  b) Execute tool                 │                 │
│    │  c) Format tool_result           │                 │
│    │  d) Append to messages           │                 │
│    └──────────────┬──────────────────┘                 │
│                   │                                    │
│         ▼ (if tool_use found)                          │
│  6. LOOP → back to step 2 with updated messages        │
│                                                        │
│         ▼ (if no tool_use / stop_reason=end_turn)      │
│  7. Save session, update history                       │
│                                                        │
└──────────────────────────────────────────────────────┘
```

### Key Functions (mangled names)

| Function | Role |
|----------|------|
| `VX()` | API call wrapper — sends model, system, messages, tools |
| `tR()` | Low-level Messages API call with retry/error handling |
| `Zu8()` | Tool invocation orchestrator — dispatches all tool_use blocks |
| `xq()` | Prompt assembler — joins prompt blocks into final string |

### Context Window Management

Three compaction strategies, all accessible via the `compact` local command:

| Strategy | Trigger | Mechanism |
|----------|---------|-----------|
| **Auto-compact** | Token budget exceeded | `reactiveCompactOnPromptTooLong()` — automatic |
| **Reactive compact** | Near-limit detection | Proactive compression before API rejects |
| **Manual compact** | User runs `/compact` | User-controlled with optional custom instructions |

Compaction calls `TG6()` which:
1. Runs pre_compact hooks
2. Summarizes conversation into condensed form
3. Replaces message history with summary
4. Preserves key context (tool results, decisions)
5. Clears caches (`l2.cache.clear()`)

---

## 4. Prompt Construction

### Assembly Pipeline

```
x0(env, context, mcpServers, modifiers)     ← Entry point
    │
    ├─▶ [Block 1] Base System Prompt (STATIC)
    │   ├─ Identity: "You are Claude Code, Anthropic's official CLI for Claude"
    │   ├─ Environment: CWD, platform, shell, OS version, model info
    │   ├─ Tool catalog: descriptions, usage rules, parameter guidance
    │   ├─ Behavior rules: tone, safety, code quality, reversibility
    │   ├─ Skill descriptions: available /commands and their triggers
    │   └─ MCP server instructions
    │
    │   cacheScope: "org"  ← cached across organization (cost savings)
    │
    ├─▶ [Block 2] PROMPT CACHE BOUNDARY
    │
    ├─▶ [Block 3] Dynamic Context via TE1() → <system-reminder>
    │   ├─ # claudeMd
    │   │   ├─ ~/.claude/CLAUDE.md (global user instructions)
    │   │   ├─ /project/CLAUDE.md (project instructions)
    │   │   └─ Nested CLAUDE.md files (repo subdirectories)
    │   │
    │   ├─ # gitStatus
    │   │   ├─ Current branch
    │   │   ├─ Main branch
    │   │   ├─ Status (staged/unstaged/untracked)
    │   │   └─ Recent commits (last ~5)
    │   │   Note: "This is a snapshot in time, will not update during conversation"
    │   │
    │   ├─ # currentDate
    │   │   └─ "Today's date is YYYY-MM-DD"
    │   │
    │   ├─ # memory (auto-memory)
    │   │   └─ Contents of MEMORY.md index
    │   │
    │   └─ # skills
    │       └─ Available user skills with trigger descriptions
    │
    │   cacheScope: null  ← session-only (personalized)
    │
    ├─▶ [Block 4] <available-deferred-tools>
    │   └─ List of MCP tool names (schemas fetched on-demand)
    │
    ├─▶ [Block 5] --append-system-prompt (optional)
    │   └─ User/team custom additions
    │
    └─▶ xq([blocks]) → Final assembled system prompt string
```

### CLAUDE.md Loading Chain

```
Priority (highest → lowest):
1. --system-prompt flag        → REPLACES entire base prompt
2. ~/.claude/CLAUDE.md         → Global user instructions
3. /project/CLAUDE.md          → Project-level instructions
4. .claude/CLAUDE.md           → Repo-level instructions
5. Nested CLAUDE.md            → Subdirectory instructions
6. --append-system-prompt      → Appended after all
7. Team/teammate additions     → Appended for team mode
```

External includes (CLAUDE.md importing files outside CWD) require explicit user approval via a dialog.

### System-Reminder Block Format

```xml
<system-reminder>
As you answer the user's questions, you can use the following context:

# claudeMd
[Contents of CLAUDE.md files]

# gitStatus
[Git status snapshot]

# currentDate
Today's date is 2026-03-16.

IMPORTANT: this context may or may not be relevant to your tasks.
You should not respond to this context unless it is highly relevant to your task.
</system-reminder>
```

---

## 5. Tool System

### Tool Catalog (25 built-in tools)

**File Operations:**
| Tool | Input Key Fields | Description |
|------|-----------------|-------------|
| FileRead | `file_path`, `offset?`, `limit?`, `pages?` | Read file, image, PDF, notebook |
| FileWrite | `file_path`, `content` | Create/overwrite file |
| FileEdit | `file_path`, `old_string`, `new_string`, `replace_all?` | Exact string replacement |
| Glob | `pattern`, `path?` | File pattern matching |
| Grep | `pattern`, `path?`, `glob?`, `type?`, `output_mode?` | ripgrep-powered search |
| NotebookEdit | `notebook_path`, `cell_*` params | Jupyter notebook editing |

**Execution:**
| Tool | Input Key Fields | Description |
|------|-----------------|-------------|
| Bash | `command`, `timeout?`, `description` | Shell command execution |
| Agent | `prompt`, `subagent_type?`, `isolation?`, `run_in_background?` | Spawn sub-agent |

**Web:**
| Tool | Input Key Fields | Description |
|------|-----------------|-------------|
| WebFetch | `url`, `prompt?`, `raw?` | Fetch URL content |
| WebSearch | `query`, `allowed_domains?` | Web search |

**Interaction:**
| Tool | Input Key Fields | Description |
|------|-----------------|-------------|
| AskUserQuestion | `question`, `body?`, `default?` | Ask user for input |
| ExitPlanMode | `plan` | Exit plan mode with proposed plan |
| Config | *(various settings)* | Modify runtime config |

**Task Management:**
| Tool | Input Key Fields | Description |
|------|-----------------|-------------|
| TodoWrite | `todos` | Write/update todo items |
| TaskOutput | `task_id` | Read background task output |
| TaskStop | `task_id` | Stop background task |

**Workspace:**
| Tool | Input Key Fields | Description |
|------|-----------------|-------------|
| EnterWorktree | `branch_name?` | Create isolated git worktree |
| ExitWorktree | `action` ("keep"/"remove") | Exit worktree |

**MCP:**
| Tool | Input Key Fields | Description |
|------|-----------------|-------------|
| Mcp | `server`, `tool`, `arguments` | Call MCP tool |
| ListMcpResources | `server?` | List MCP resources |
| ReadMcpResource | `server`, `uri` | Read MCP resource |
| SubscribeMcpResource | `server`, `uri` | Subscribe to resource changes |
| UnsubscribeMcpResource | `server`, `uri` | Unsubscribe |
| SubscribePolling | `interval_seconds` | Start polling |
| UnsubscribePolling | *(none)* | Stop polling |

### Tool Dispatch Flow

```
API Response contains tool_use block
    │
    ├─ tool_use_id: "toolu_abc123"
    ├─ name: "Bash"  (or "mcp__server__tool")
    └─ input: { command: "ls -la", description: "List files" }
    │
    ▼
Zu8() — Tool Invocation Orchestrator
    │
    ├─ Is MCP tool? (name starts with "mcp__")
    │   ├─ Yes → pN() parses → {serverName, toolName}
    │   │         → Route to MCP client
    │   └─ No → Route to built-in handler
    │
    ├─ Permission Check (see §7)
    │   ├─ Always-allowed? → proceed
    │   ├─ Auto-mode? → classifier check
    │   └─ Default? → TUI permission dialog
    │
    ├─ Execute Tool
    │   └─ Returns content blocks (text, images, errors)
    │
    └─ Format tool_result
        ├─ tool_use_id: "toolu_abc123"
        ├─ type: "tool_result"
        └─ content: [{type: "text", text: "..."}]
```

### Deferred Tool Loading

MCP tools are **not** fully expanded in the system prompt. Instead:

1. Tool names listed in `<available-deferred-tools>` block
2. LLM uses `ToolSearch` to fetch schemas on-demand
3. Query formats: `"select:ToolA,ToolB"` or keyword search
4. Returns full JSON schema in `<functions>` block
5. Tool becomes callable after schema is fetched

This reduces system prompt size and API costs.

---

## 6. Skill & Plugin System

### Skill Types

| Type | Execution | Examples |
|------|-----------|---------|
| **prompt** | LLM executes with injected instructions | `/commit`, `/simplify`, `/insights` |
| **local** | TUI handles directly, no LLM | `/compact`, `/model`, `/theme` |

### Built-in Prompt Skills

| Skill | Allowed Tools | What It Does |
|-------|---------------|-------------|
| `commit` | `Bash(git add/status/commit:*)` | Stage + commit with conventional message |
| `commit-push-pr` | `Bash(git/gh:*)`, ToolSearch, Slack MCP | Full commit→push→PR workflow |
| `init-verifiers` | TodoWrite | Create verification skills for CI-like checks |
| `insights` | *(none)* | Analyze session history, generate usage report |
| `simplify` | *(none)* | Review changed code for quality and efficiency |
| `keybindings-help` | Read | Help customize keyboard shortcuts |

### Skill Registration API

```js
lw({
  name: "skill-name",                    // Slash command name
  description: "When to use this...",     // Trigger description for LLM
  allowedTools: ["Bash(git:*)"],         // Tool restrictions (optional)
  userInvocable: true,                    // Can user type /skill-name?
  isEnabled: () => boolean,               // Feature gate
  isHidden: false,                        // Hidden from listings?
  source: "builtin",                      // "builtin" | "user" | "plugin"
  progressMessage: "doing something...",  // Shown while skill runs
  async getPromptForCommand(args, ctx) {  // Returns prompt blocks
    return [{ type: "text", text: "..." }];
  }
});
```

### User Skill Format (SKILL.md)

```yaml
---
name: my-skill
description: What this skill does and when to trigger it
allowed-tools:
  - Bash(npm test:*)
  - FileEdit
---

## Instructions for the LLM

When this skill is invoked, do the following:
1. ...
2. ...
```

**File locations:**
- `~/.claude/skills/<name>/SKILL.md` — Personal (follows you across repos)
- `.claude/skills/<name>/SKILL.md` — Repo-local (shared with team)
- Optional: `references/*.md` (injected as context), `templates/*` (used by prompts)

### Plugin Architecture

Plugins are installed from marketplace repositories and provide:
- **Skills**: Additional `/commands`
- **MCP servers**: Additional tool providers
- **Hooks**: Lifecycle event handlers

**Manifest** (`.claude-plugin/plugin.json`):
```json
{
  "manifest_version": "1.0",
  "name": "plugin-name",
  "version": "1.0.0",
  "server": {
    "type": "node",
    "entry_point": "server.js",
    "mcp_config": {
      "command": "node",
      "args": ["server.js"],
      "env": {},
      "platform_overrides": {}
    }
  },
  "tools": [{ "name": "tool-name", "description": "..." }],
  "prompts": [{ "name": "prompt-name", "text": "..." }],
  "user_config": {}
}
```

Validated with Zod schemas. Template variables (`${user_config.key}`, `__dirname`) are interpolated at runtime.

---

## 7. Permission Model

### 6 Permission Modes

| Mode | Behavior | Use Case |
|------|----------|----------|
| `default` | Prompt user for each tool action | Normal interactive use |
| `plan` | Require plan approval before execution | High-stakes changes |
| `auto` | Auto-approve with safety classifier | Trusted automation |
| `acceptEdits` | Auto-accept file edits only | Semi-automated coding |
| `dontAsk` | No confirmation prompts | Scripted/CI use |
| `bypassPermissions` | Skip all checks | `--dangerously-skip-permissions` |

### Auto-Mode Safety Classifier (2-stage)

When `auto` mode is active, a classifier runs before each tool use:

```
Tool Use Request
    │
    ▼
Stage 1: Fast Check (256 max tokens)
    ├─ XML-based quick risk assessment
    ├─ Low latency, runs on every tool call
    └─ Decision: ALLOW / ESCALATE
         │
    ┌────┘ (if ESCALATE)
    ▼
Stage 2: Thinking Check (4096 max tokens)
    ├─ Extended analysis with reasoning
    ├─ Considers context, tool, arguments
    └─ Decision: ALLOW / DENY
```

Both stages call the same Messages API (`tR()`) but with different token budgets.

### Always-Allow Rules

Skills and user config can define patterns that bypass permission prompts:
```
"Bash(git add:*)"      → any git add command
"Bash(npm test:*)"     → any npm test command
"FileEdit"             → all file edits
"mcp__server__tool"    → specific MCP tool
```

### Permission UX Flow (TUI)

```
┌─────────────────────────────────────────┐
│ Claude wants to run: Bash               │
│                                         │
│ $ npm install express                   │
│                                         │
│ [Allow once] [Allow always] [Deny]      │
│                                         │
│ (Enter to allow, Esc to deny)           │
└─────────────────────────────────────────┘
```

---

## 8. Sub-Agent & Team Orchestration

### Sub-Agent Types

| Type | Tools Available | Use Pattern |
|------|----------------|-------------|
| `general-purpose` | All | Default when `subagent_type` omitted |
| `Explore` | Read-only (no Edit/Write/NotebookEdit) | Codebase search & discovery |
| `Plan` | Read-only (no Edit/Write/NotebookEdit) | Architecture design |
| `statusline-setup` | Read, Edit | Configure status line |
| `claude-code-guide` | Glob, Grep, Read, WebFetch, WebSearch | Answer Claude Code questions |
| `code-reviewer` | Read-only | Independent code review |
| `test-runner` | All | Post-implementation testing |
| `build-validator` | All | Build verification |
| `custom` | Configurable | Plugin/team-defined agents |

### Agent Isolation Modes

| Mode | Mechanism | When Used |
|------|-----------|-----------|
| **In-process** | Shared Node.js process | Default for sub-agents |
| **Worktree** | `git worktree add` creates isolated repo copy | `isolation: "worktree"` |
| **Background** | Async execution with output file | `run_in_background: true` |
| **tmux** | Separate tmux pane | Teammate mode |

### Teammate / Team Mode

Multi-agent orchestration for complex workflows:

```
Team Context:
├── agentId: unique identifier
├── agentName: display name
├── teamName: team identifier
├── agentColor: UI color
└── planModeRequired: boolean

Teammate Modes:
├── "auto" — system chooses (default)
├── "tmux" — each teammate in separate tmux pane
└── "in-process" — teammates share Node.js process

Lifecycle Events:
├── TeammateIdle — teammate about to go idle
├── SendMessage — inter-agent communication
└── Custom agent instructions injected via appendSystemPrompt
```

---

## 9. CLI & TUI Layer

### CLI Framework

**Commander.js** handles argument parsing with:
- Positional arguments (prompt text)
- Flags: `--model`, `--print`, `--resume`, `--continue`, `--verbose`
- System prompt: `--system-prompt`, `--system-prompt-file`, `--append-system-prompt`
- Permission: `--permission-mode`, `--dangerously-skip-permissions`
- Remote: `--remote`, `--teleport`, `--tmux`
- Subcommands: `mcp`, `config`, `update`

### TUI Architecture (React/Ink)

The terminal UI is built with **React** and **Ink** (React renderer for CLI):

| Component (mangled) | Purpose |
|---------------------|---------|
| `m` | Box — flexbox layout container |
| `T` | Text — styled text output |
| `P8` | Select — option picker |
| `S8` | Dialog — modal dialog with border |
| `EK` | TextInput — text entry field |
| `h5` | Box with color border |
| `b8` | Shortcut hints bar |
| `e1` | Individual shortcut hint |
| `$8` | Action-bound shortcut |
| `jV` | Diff view (unified diff rendering) |
| `L7` | Hyperlink (clickable URL) |

### Settings Panel (30+ settings)

The `/config` command opens a comprehensive settings panel:

| Setting | Type | Description |
|---------|------|-------------|
| `autoCompactEnabled` | boolean | Auto-compact when nearing token limit |
| `thinkingEnabled` | boolean | Extended thinking mode |
| `fastMode` | boolean | Fast output mode |
| `verbose` | boolean | Show verbose output |
| `fileCheckpointingEnabled` | boolean | Rewind code via checkpoints |
| `editorMode` | enum | normal / vim |
| `defaultPermissionMode` | enum | default / plan / auto / ... |
| `theme` | managed | 6 themes (dark/light × normal/daltonized/ANSI) |
| `outputStyle` | managed | Communication style |
| `language` | managed | Response language |
| `model` | managed | Model selection |
| `autoUpdatesChannel` | managed | latest / stable |
| `diffTool` | enum | terminal / auto |
| `claudeInChromeDefaultEnabled` | boolean | Chrome integration |
| `remoteControlAtStartup` | enum | true/false/default |
| `teammateMode` | enum | auto/tmux/in-process |
| ... | ... | ~15 more settings |

### Themes

| Theme | Description |
|-------|-------------|
| `dark` | Dark mode (default) |
| `light` | Light mode |
| `dark-daltonized` | Dark mode (colorblind-friendly) |
| `light-daltonized` | Light mode (colorblind-friendly) |
| `dark-ansi` | Dark mode (ANSI colors only) |
| `light-ansi` | Light mode (ANSI colors only) |

---

## 10. Session & State Management

### State Layers

```
┌─────────────────────────────────────────────┐
│ In-Memory State (Zustand-like store)         │
│                                              │
│ gA()  — state setter                         │
│ M1(selector) — reactive state reader         │
│ i9()  — raw store access                     │
│                                              │
│ Fields: mainLoopModel, fastMode, verbose,    │
│   thinkingEnabled, toolPermissionContext,     │
│   settings, isBriefOnly, replBridgeEnabled,  │
│   promptSuggestionEnabled, effortValue, ...  │
├─────────────────────────────────────────────┤
│ Local Settings (~/.claude/settings.json)      │
│                                              │
│ n1() — write    X1() — read                  │
│                                              │
│ theme, editorMode, autoCompactEnabled,       │
│ preferredNotifChannel, diffTool,             │
│ customApiKeyResponses, ...                   │
├─────────────────────────────────────────────┤
│ User Settings (synced across devices)         │
│                                              │
│ ZA() — write    h8("userSettings") — read    │
│                                              │
│ effortLevel, permissions.defaultMode,        │
│ fastMode, syntaxHighlightingDisabled, ...    │
├─────────────────────────────────────────────┤
│ Session Persistence (~/.claude/sessions/)     │
│                                              │
│ JSONL format — one JSON object per line       │
│ Full message history with content blocks      │
│ Supports: resume, fork, teleport             │
└─────────────────────────────────────────────┘
```

### Runtime Directory Structure

```
~/.claude/
├── CLAUDE.md              Global user instructions
├── settings.json          Local settings (n1/X1)
├── .mcp.json              MCP server configuration
├── history.jsonl           Conversation history log
├── sessions/              Per-session data (JSONL)
├── skills/                User-installed skills
├── plugins/               Plugin config
│   ├── blocklist.json
│   ├── known_marketplaces.json
│   └── marketplaces/
├── plans/                 Plan mode documents
├── tasks/                 Task tracking
├── todos/                 TodoWrite artifacts
├── file-history/          Code checkpoint snapshots
├── shell-snapshots/       Shell environment snapshots
├── session-env/           Per-session env data
├── paste-cache/           Clipboard paste cache
├── debug/                 Debug logs
├── statsig/               Feature flag cache
├── telemetry/             Telemetry queue
├── backups/               Backup data
└── projects/<hash>/       Per-project settings & memory
    └── memory/
        ├── MEMORY.md      Memory index
        └── *.md           Individual memory files
```

---

## 11. External Integrations

### Anthropic Messages API

```
POST /v1/messages
Content-Type: application/json

{
  "model": "claude-opus-4-6",
  "max_tokens": 16384,
  "stream": true,
  "system": [
    { "type": "text", "text": "...", "cache_control": { "type": "ephemeral" } }
  ],
  "messages": [
    { "role": "user", "content": [{ "type": "text", "text": "..." }] },
    { "role": "assistant", "content": [{ "type": "text", "text": "..." }] }
  ],
  "tools": [
    { "name": "Bash", "description": "...", "input_schema": { ... } }
  ]
}
```

Response via Server-Sent Events (SSE):
```
event: message_start
data: {"type": "message_start", "message": {...}}

event: content_block_start
data: {"type": "content_block_start", "index": 0, ...}

event: content_block_delta
data: {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "..."}}

event: content_block_stop
event: message_delta
event: message_stop
```

### Authentication Mechanisms

| Method | Storage | Use Case |
|--------|---------|----------|
| `ANTHROPIC_API_KEY` env | Environment variable | Direct API access |
| OAuth | macOS Keychain (`security`) | Default for end users |
| Session token | `CLAUDE_CODE_SESSION_ACCESS_TOKEN` env | Remote/CI sessions |

Keychain operations use macOS `security` CLI:
- `security add-generic-password` / `security find-generic-password` / `security delete-generic-password`

### Telemetry

All analytics events use the `d(eventName, payload)` function:

```js
d("tengu_model_command_menu_effort", { effort: "high" })
d("tengu_config_changed", { key: "theme", value: "dark" })
d("tengu_auto_compact_setting_changed", { enabled: true })
d("tengu_remote_create_session", { has_initial_prompt: "true" })
```

Event prefix: always `tengu_*` (internal codename for Claude Code).

### Feature Flags (Statsig)

```js
M8("tengu_feature_name", defaultValue)   // Non-blocking check
tE1("tengu_feature_name")                // Blocking check (await)
JE("tengu_config_name", defaultConfig)   // Dynamic config
```

Cache stored in `~/.claude/statsig/`.

### MCP (Model Context Protocol)

Configuration in `~/.claude/.mcp.json`:
```json
{
  "mcpServers": {
    "server-name": {
      "command": "node",
      "args": ["path/to/server.js"],
      "env": { "KEY": "value" }
    }
  }
}
```

Tools from MCP servers are namespaced: `mcp__serverName__toolName`
- Parsed by `pN()` function
- Created by `RK8(serverName, toolName)`
- Display name extracted by `JC6()`

### Remote Control / REPL Bridge

- **Teleport**: `--teleport <sessionId>` joins a remote session
- **Remote**: `--remote` creates a new remote session
- **REPL Bridge**: Bidirectional control for IDE integrations
- Feature-gated via `tengu_ccr_bridge` Statsig flag

### Claude in Chrome

Browser integration that:
1. Detects Chrome/browser context
2. Injects MCP config for browser tools
3. Appends browser-specific system prompt
4. Can be disabled via `claudeInChromeDefaultEnabled` setting

---

## 12. Internal Conventions

### Naming Patterns

| Pattern | Meaning |
|---------|---------|
| `tengu_*` | Telemetry event names (internal codename) |
| `E()` | Lazy module initializer |
| `N1()` | Named export definer |
| `lw()` | Skill registration |
| `d()` | Telemetry event dispatch |
| `M8()` | Feature flag check |
| `ZA()` | User settings write |
| `n1()` | Local settings write |
| `gA()` | Zustand store setter |
| `M1()` | Zustand store selector |
| `k()` | Debug logger |
| `z6()` | Error reporter |
| `w1` | Chalk (terminal colors) |
| `a6` | Icons/symbols object |

### Important Constants

```js
VERSION: "2.1.75"
BUILD_TIME: "2026-03-13T15:49:35Z"
PACKAGE_URL: "@anthropic-ai/claude-code"
README_URL: "https://code.claude.com/docs/en/overview"
FEEDBACK_CHANNEL: "https://github.com/anthropics/claude-code/issues"
```

### Model IDs Referenced in Bundle

| Model ID | Generation |
|----------|-----------|
| `claude-opus-4-6` | Current Opus (newest) |
| `claude-opus-4-5-20251101` | Opus 4.5 |
| `claude-sonnet-4-6` | Current Sonnet |
| `claude-3-7-sonnet-20250219` | Claude 3.7 Sonnet |
| `claude-3-5-haiku-20241022` | Current Haiku |
| `claude-3-5-sonnet-20241022` | Legacy Sonnet |
| `claude-3-opus-20240229` | Legacy Opus |

### Hook System

```
Hook Types:
├── user-prompt-submit-hook  → validates before LLM call
├── pre_tool                 → runs before tool execution
├── post_tool                → runs after tool execution
├── pre_compact              → runs before context compression
├── init                     → runs on session initialization
└── maintenance              → periodic maintenance tasks

Blocking: return { blockingError: "reason" } to prevent operation
```

---

## Appendix: Reverse Engineering Methodology

### Attack Vectors Used

1. **sdk-tools.d.ts** (Rosetta Stone) — Unminified TypeScript definitions gave us the complete tool catalog with exact parameter schemas
2. **String literal mining** — Minifier preserves strings; grep for prompts, error messages, event names, API endpoints
3. **Export tracing** — 4 named exports (`main`, `startDeferredPrefetches`, `showSetupScreens`, `completeOnboarding`) as entry points
4. **Pattern recognition** — Commander.js CLI patterns, React/Ink components, Zustand store patterns identifiable even in minified code
5. **Registration function tracing** — `lw()` for skills, `E()` for modules, `d()` for telemetry revealed the plugin points
6. **Runtime directory analysis** — `~/.claude/` structure reveals persistence model, feature scope, and data flow

### What Minification Hides

- Original function/variable names → mangled to 1-3 char identifiers
- Module boundaries → flattened into single scope with lazy init
- Comments and documentation → stripped entirely
- TypeScript types → erased (except in sdk-tools.d.ts)
- Import paths → resolved and inlined

### What Minification Preserves

- String literals (prompts, error messages, event names, API paths)
- Object property names used in JSON (API fields, config keys)
- Control flow structure (if/else, switch, loops)
- Function signatures (parameter count)
- Regular expressions
- Template literals (backtick strings with ${} interpolation)
